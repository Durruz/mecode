//! Bounded desktop-only command log. Output never enters the shared event bus.
use crate::{AgentId, Hub};
use serde::Serialize;
use std::collections::VecDeque;

const MAX_COMMANDS: usize = 160;
const MAX_ROOM: usize = 48;
const MAX_OUTPUT: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    Start {
        id: String,
        command: String,
    },
    Delta {
        id: String,
        text: String,
    },
    End {
        id: String,
        output: Option<String>,
        code: Option<i64>,
        failed: bool,
    },
}

#[derive(Clone, Serialize)]
pub struct Command {
    id: u64,
    agent: AgentId,
    command: String,
    output: String,
    state: &'static str,
    code: Option<i64>,
    truncated: bool,
}

struct Row {
    room: String,
    tool: String,
    revision: u64,
    data: Command,
    // Keep an incomplete line private until secrets split across deltas can be masked.
    pending: String,
}

#[derive(Default)]
pub(super) struct Console {
    revision: u64,
    rows: VecDeque<Row>,
}

#[derive(Serialize)]
pub struct Snapshot {
    revision: u64,
    ids: Vec<u64>,
    changes: Vec<Command>,
}

fn mask(text: &str, redact: &impl Fn(String) -> String) -> String {
    let clean = redact(text.to_owned());
    let mut result = String::new();
    for line in clean.split_inclusive('\n') {
        let lower = line.to_ascii_lowercase();
        if [
            "authorization:",
            "bearer ",
            "api_key=",
            "api-key:",
            "api_key:",
            "password=",
            "token=",
            "--token ",
            "--api-key ",
            "--password ",
            "-----begin ",
            "sk-ant-",
            "x-api-key:",
            "access_key=",
            "secret=",
            "sk-proj-",
            "ghp_",
            "github_pat_",
        ]
        .iter()
        .any(|key| lower.contains(key))
        {
            result.push_str("[закрытые данные]");
            if line.ends_with('\n') {
                result.push('\n');
            }
        } else {
            result.push_str(line);
        }
    }
    result
}

impl Row {
    fn append(&mut self, text: &str, last: bool, redact: &impl Fn(String) -> String) {
        if self.data.truncated {
            return;
        }
        let space = MAX_OUTPUT.saturating_sub(self.data.output.len() + self.pending.len());
        let end = text.floor_char_boundary(space.min(text.len()));
        self.pending.push_str(&text[..end]);
        let clipped = end < text.len();
        let boundary = if last && !clipped {
            self.pending.len()
        } else {
            self.pending.rfind('\n').map_or(0, |i| i + 1)
        };
        if boundary > 0 {
            self.data
                .output
                .push_str(&mask(&self.pending[..boundary], redact));
            self.pending.drain(..boundary);
        }
        if clipped {
            // A single huge line must not make the entire preview disappear.
            self.data.output.push_str(&mask(&self.pending, redact));
            self.pending.clear();
            self.data.truncated = true;
        }
        if self.data.output.len() > MAX_OUTPUT {
            self.data
                .output
                .truncate(self.data.output.floor_char_boundary(MAX_OUTPUT));
            self.data.truncated = true;
        }
    }
}

impl Console {
    pub(super) fn record(
        &mut self,
        room: &str,
        agent: AgentId,
        event: ShellEvent,
        redact: &impl Fn(String) -> String,
    ) {
        let tool = match &event {
            ShellEvent::Start { id, .. }
            | ShellEvent::Delta { id, .. }
            | ShellEvent::End { id, .. } => id,
        };
        let open = self.rows.iter().rposition(|r| {
            r.room == room && r.data.agent == agent && r.tool == *tool && r.data.state == "running"
        });
        if let ShellEvent::Start { id, command } = event {
            if open.is_some() || command.trim().is_empty() || id.is_empty() || id.len() > 512 {
                return;
            }
            if self.rows.iter().filter(|r| r.room == room).count() >= MAX_ROOM
                && let Some(i) = self.rows.iter().position(|r| r.room == room)
            {
                self.rows.remove(i);
            }
            if self.rows.len() >= MAX_COMMANDS {
                self.rows.pop_front();
            }
            self.revision += 1;
            self.rows.push_back(Row {
                room: room.into(),
                tool: id,
                revision: self.revision,
                pending: String::new(),
                data: Command {
                    id: self.revision,
                    agent,
                    command: crate::agents::clip(&mask(&command, redact), 8192),
                    output: String::new(),
                    code: None,
                    state: "running",
                    truncated: false,
                },
            });
            return;
        }
        // Ignore tool results for reads, edits, MCP tools and unrelated calls.
        let Some(row) = open.map(|i| &mut self.rows[i]) else {
            return;
        };
        match event {
            ShellEvent::Delta { text, .. } => {
                if row.data.truncated {
                    return;
                }
                row.append(&text, false, redact);
            }
            ShellEvent::End {
                output,
                code,
                failed,
                ..
            } => {
                if let Some(full) = output.filter(|s| !s.is_empty()) {
                    row.pending.clear();
                    row.data.output.clear();
                    row.data.truncated = false;
                    row.append(&full, true, redact);
                } else {
                    row.append("", true, redact);
                }
                row.data.code = code;
                row.data.state = if failed || code.is_some_and(|c| c != 0) {
                    "failed"
                } else {
                    "done"
                };
            }
            ShellEvent::Start { .. } => unreachable!(),
        }
        self.revision += 1;
        row.revision = self.revision;
    }

    pub(super) fn finish_turn(
        &mut self,
        room: &str,
        agent: AgentId,
        cancelled: bool,
        redact: &impl Fn(String) -> String,
    ) {
        for row in &mut self.rows {
            if row.room == room && row.data.agent == agent && row.data.state == "running" {
                row.append("", true, redact);
                row.data.state = if cancelled { "stopped" } else { "unknown" };
                self.revision += 1;
                row.revision = self.revision;
            }
        }
    }

    pub(super) fn forget(&mut self, room: &str) {
        self.rows.retain(|r| r.room != room);
    }

    fn snapshot(&self, room: &str, since: u64) -> Snapshot {
        let mut result = Snapshot {
            revision: self.revision,
            ids: vec![],
            changes: vec![],
        };
        for r in self.rows.iter().filter(|r| r.room == room) {
            result.ids.push(r.data.id);
            if r.revision > since || since > self.revision {
                result.changes.push(r.data.clone());
            }
        }
        result
    }
}

impl Hub {
    pub fn agent_terminal(&self, room: &str, since: u64) -> Snapshot {
        self.console.lock().unwrap().snapshot(room, since)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ShellEvent::*;

    fn start(id: &str) -> ShellEvent {
        Start {
            id: id.into(),
            command: "echo hello".into(),
        }
    }

    #[test]
    fn interleaved_calls_are_isolated_and_aggregate_replaces_deltas() {
        let mut log = Console::default();
        let mask = |s: String| s.replace("secret-value", "***");
        for (room, agent) in [
            ("a", AgentId::Claude),
            ("b", AgentId::Claude),
            ("a", AgentId::Codex),
        ] {
            log.record(room, agent, start("1"), &mask);
        }
        let record = |log: &mut Console, event| log.record("a", AgentId::Claude, event, &mask);
        record(&mut log, start("1"));
        record(
            &mut log,
            Delta {
                id: "1".into(),
                text: "line\nsecret-".into(),
            },
        );
        let snapshot = log.snapshot("a", 0);
        assert_eq!(snapshot.ids.len(), 2);
        assert_eq!(snapshot.changes[0].output, "line\n");
        record(
            &mut log,
            Delta {
                id: "1".into(),
                text: "value\n".into(),
            },
        );
        let update = log.snapshot("a", snapshot.revision);
        assert_eq!(update.changes.len(), 1);
        assert_eq!(update.changes[0].output, "line\n***\n");
        record(
            &mut log,
            End {
                id: "1".into(),
                output: Some("line\nsecret-value\n".into()),
                code: Some(1),
                failed: false,
            },
        );
        let result = log.snapshot("a", update.revision);
        assert_eq!(result.changes[0].state, "failed");
        assert_eq!(result.changes[0].output, "line\n***\n");
        assert_eq!(log.snapshot("b", 0).changes[0].output, "");
        log.finish_turn("a", AgentId::Codex, true, &mask);
        assert_eq!(log.snapshot("a", 0).changes[1].state, "stopped");
        log.forget("a");
        assert!(log.snapshot("a", 0).ids.is_empty());
        assert_eq!(log.snapshot("b", 0).ids.len(), 1);
    }

    #[test]
    fn bounded_unicode_output_and_unrelated_tool_results() {
        let mut log = Console::default();
        let record = |log: &mut Console, event| {
            log.record("a", AgentId::Claude, event, &std::convert::identity)
        };
        record(
            &mut log,
            End {
                id: "read".into(),
                output: Some("private".into()),
                code: None,
                failed: false,
            },
        );
        assert!(log.snapshot("a", 0).ids.is_empty());
        for id in 0..=MAX_ROOM {
            record(&mut log, start(&format!("t{id}")));
        }
        record(
            &mut log,
            End {
                id: format!("t{MAX_ROOM}"),
                output: Some(format!(
                    "Authorization: Bearer abc\n{}",
                    "ф".repeat(MAX_OUTPUT)
                )),
                code: Some(0),
                failed: false,
            },
        );
        let result = log.snapshot("a", 0);
        assert_eq!(result.ids.len(), MAX_ROOM);
        let last = result.changes.last().unwrap();
        assert!(last.truncated && last.output.len() <= MAX_OUTPUT);
        assert!(!last.output.contains("abc"));
        assert!(log.snapshot("a", result.revision).changes.is_empty());
    }
}
