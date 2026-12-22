//! Команды и инструменты, которые агент запустил и ещё не завершил.
//! Пока они идут, молчание CLI нормально: сборка или тесты могут долго ничего не печатать.

use std::collections::HashSet;

use serde_json::Value;

#[derive(Default)]
pub(super) struct Running(HashSet<String>);

impl Running {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn set(&mut self, id: &Value, active: bool) {
        let Some(id) = id.as_str() else { return };
        if active {
            self.0.insert(id.to_owned());
        } else {
            self.0.remove(id);
        }
    }

    /// Строка JSONL от Claude Code, `codex exec` или FreeHand.
    pub(super) fn observe(&mut self, line: &Value) {
        let blocks = || line["message"]["content"].as_array().into_iter().flatten();
        match line["type"].as_str() {
            Some("assistant") => {
                for block in blocks().filter(|block| block["type"] == "tool_use") {
                    self.set(&block["id"], true);
                }
            }
            Some("user") => {
                for block in blocks().filter(|block| block["type"] == "tool_result") {
                    self.set(&block["tool_use_id"], false);
                }
            }
            Some("item.started") => self.codex_item(&line["item"], true),
            Some("item.completed") => self.codex_item(&line["item"], false),
            Some("shell_start") => self.set(&line["type"], true),
            Some("shell_end") => self.set(&Value::from("shell_start"), false),
            // Ход закончен: потерянное событие о завершении не должно отключить отсчёт навсегда.
            Some("result" | "turn.completed" | "turn.failed") => self.0.clear(),
            _ => {}
        }
    }

    /// Элемент хода Codex. План и рассуждения сюда не входят: план открыт до конца хода.
    pub(super) fn codex_item(&mut self, item: &Value, active: bool) {
        if matches!(
            item["type"].as_str(),
            Some(
                "command_execution" | "mcp_tool_call" | "collab_tool_call"
                    | "commandExecution" | "mcpToolCall" | "collabAgentToolCall" | "dynamicToolCall"
            )
        ) {
            self.set(&item["id"], active);
        }
    }

    /// Вызов инструмента ACP: статус может прийти сразу или отдельным обновлением.
    pub(super) fn acp_update(&mut self, update: &Value) {
        let started = match update["sessionUpdate"].as_str() {
            Some("tool_call") => true,
            Some("tool_call_update") => false,
            _ => return,
        };
        match update["status"].as_str() {
            Some("completed" | "failed") => self.set(&update["toolCallId"], false),
            Some("in_progress") => self.set(&update["toolCallId"], true),
            _ if started => self.set(&update["toolCallId"], true),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follows_commands_of_every_agent() {
        for (start, end) in [
            (
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Bash"}]}}),
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t"}]}}),
            ),
            (
                json!({"type":"item.started","item":{"id":"i","type":"command_execution"}}),
                json!({"type":"item.completed","item":{"id":"i","type":"command_execution"}}),
            ),
            (json!({"type":"shell_start","text":"sleep 600"}), json!({"type":"shell_end"})),
            (
                json!({"type":"item.started","item":{"id":"i","type":"mcp_tool_call"}}),
                json!({"type":"turn.completed"}),
            ),
        ] {
            let mut running = Running::default();
            running.observe(&start);
            assert!(!running.is_empty(), "{start}");
            running.observe(&json!({"type":"system"}));
            assert!(!running.is_empty(), "посторонняя строка не завершает команду");
            running.observe(&end);
            assert!(running.is_empty(), "{end}");
        }
    }

    #[test]
    fn parallel_commands_and_plans_are_told_apart() {
        let mut running = Running::default();
        running.observe(&json!({"type":"item.started","item":{"id":"plan","type":"todo_list"}}));
        assert!(running.is_empty(), "план не команда");
        for id in ["a", "b"] {
            running.codex_item(&json!({"id":id,"type":"commandExecution"}), true);
        }
        running.codex_item(&json!({"id":"a","type":"commandExecution"}), false);
        assert!(!running.is_empty());
        running.codex_item(&json!({"id":"b","type":"commandExecution"}), false);
        assert!(running.is_empty());
    }

    #[test]
    fn acp_status_opens_and_closes_a_call() {
        let mut running = Running::default();
        let mut step = |kind: &str, status: Value| {
            running.acp_update(&json!({"sessionUpdate":kind,"toolCallId":"c","status":status}));
            !running.is_empty()
        };
        assert!(step("tool_call", Value::Null));
        assert!(step("tool_call_update", Value::Null));
        assert!(!step("tool_call_update", json!("completed")));
        assert!(!step("tool_call_update", Value::Null), "обновление без статуса не открывает вызов заново");
        assert!(step("tool_call_update", json!("in_progress")));
        assert!(!step("tool_call_update", json!("failed")));
        assert!(!step("tool_call", json!("completed")));
    }
}
