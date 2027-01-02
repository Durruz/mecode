use super::*;
use crate::code_mode::{CODE_OPS, CodeLimits, CodeRun, CodeStatus, MCP_SERVER};
use crate::mcp::McpServerConfig;
use serde_json::{Value, json};

pub(super) struct Access {
    key: String,
    workspace: PathBuf,
    turn: CancellationToken,
}

impl Hub {
    pub(super) fn attach_code_tool(&self, room: &str, spec: &mut TurnSpec, turn: &CancellationToken) -> Option<tokio_util::sync::DropGuard> {
        if !spec.options.code_mode(spec.agent) { return None; }
        let address = self.computer.lock().unwrap().address?;
        let program = computer::bridge_program()?;
        let mut entries = self.code_access.lock().unwrap();
        let entry = entries.entry((room.into(), spec.agent)).or_insert_with(|| Access {
            key: format!("code-{}", crate::shtab::new_key()),
            workspace: spec.workspace.clone(),
            turn: turn.child_token(),
        });
        // The MCP process can stay warm between turns, but the authorization cannot.
        entry.turn.cancel();
        entry.turn = turn.child_token();
        entry.workspace.clone_from(&spec.workspace);
        spec.mcp_servers.insert(0, McpServerConfig {
            name: MCP_SERVER.into(),
            command: program.to_string_lossy().into_owned(),
            args: vec![crate::computer::BRIDGE.into()],
            env: BTreeMap::from([(crate::computer::PLACE.into(), format!("{address}/{}", entry.key))]),
            cli_agents: true,
            freehand: false,
        });
        Some(entry.turn.clone().drop_guard())
    }

    pub(super) fn revoke_code_tool(&self, room: &str) {
        self.code_access.lock().unwrap().retain(|(id, _), access| {
            if id != room { return true; }
            access.turn.cancel();
            false
        });
    }

    pub async fn code_tool_rpc(self: &Arc<Self>, key: &str, request: &Value) -> anyhow::Result<Option<Value>> {
        let (room, agent, workspace, turn) = {
            let entries = self.code_access.lock().unwrap();
            let ((room, agent), access) = entries.iter().find(|(_, entry)| entry.key == key).context("Неизвестный ключ Code Mode")?;
            (room.clone(), *agent, access.workspace.clone(), access.turn.clone())
        };
        anyhow::ensure!(self.preferences().provider_options.code_mode(agent), "Code Mode выключен");
        let Some(id) = request.get("id").filter(|id| !id.is_null()) else { return Ok(None); };
        let params = &request["params"];
        let result = match request["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "mecode-code-mode", "version": env!("CARGO_PKG_VERSION")},
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": [{
                "name": "run",
                "description": "Read and summarize project files in one isolated Python call. Helpers: list_files(path='.', pattern='*'), read_file(path, start=None, end=None), search(pattern, path='.', glob=None, max_hits=200), count_lines(path). Print only the result needed for the task. Paths are relative to the project. Network and writes are unavailable.",
                "inputSchema": {"type": "object", "required": ["program"], "additionalProperties": false,
                    "properties": {"program": {"type": "string", "maxLength": 20000}}},
                "annotations": {"readOnlyHint": true, "destructiveHint": false, "openWorldHint": false},
            }]}),
            "tools/call" => {
                let reply = async {
                    anyhow::ensure!(!turn.is_cancelled(), "Code Mode is not available in this turn.");
                    anyhow::ensure!(params["name"] == "run", "Unknown Code Mode tool.");
                    let program = params["arguments"]["program"].as_str().context("Provide a Python program.")?;
                    crate::code_mode::check_program(program)?;
                    let run = CodeRun { workspace: PathBuf::new(), program: program.into(),
                        ops: CODE_OPS.iter().map(|op| (*op).into()).collect(), allow_unsandboxed: false };
                    self.run_code_with_token(&room, run, CodeLimits::default(), turn.child_token(), Some(&workspace)).await
                }.await;
                let (payload, failed) = match reply {
                    Ok(record) => (json!({"status": record.status, "output": record.output, "error": record.error,
                        "truncated": record.truncated}), !matches!(record.status, CodeStatus::Ok)),
                    Err(error) => (json!({"error": error.to_string()}), true),
                };
                json!({"content": [{"type": "text", "text": payload.to_string()}], "isError": failed})
            }
            _ => return Ok(Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}))),
        };
        Ok(Some(json!({"jsonrpc": "2.0", "id": id, "result": result})))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn code_tools_use_the_enabled_providers_workspace_and_turn() -> anyhow::Result<()> {
        let data = std::env::temp_dir().join(format!("mecode-code-tools-{}", uuid::Uuid::new_v4()));
        let project = data.join("project");
        std::fs::create_dir_all(&project)?;
        std::fs::write(project.join("sample.txt"), "sample for Code Mode\n")?;
        let hub = Hub::new(Config::default(), &data.join("profile"))?;
        hub.computer_address("127.0.0.1:7878".parse()?);
        let room = hub.create_room("Code Mode", project.to_str().context("project path")?)?;
        let parent = CancellationToken::new();
        let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        assert!(hub.code_tool_rpc("unknown", &list).await.is_err());

        for (agent, option) in [(AgentId::Claude, "claude_code_mode"), (AgentId::Codex, "codex_code_mode")] {
            let mut spec = TurnSpec {
                agent, task: Task::Reply, workspace: room.workspace.clone(), session: None, prompt: String::new(),
                system: String::new(), inline_rules: false, pair_review: false, settings: Default::default(),
                images: vec![], extra_dirs: vec![], launch_retries: 0, options: Default::default(), env: vec![], mcp_servers: vec![],
            };
            assert!(hub.attach_code_tool(&room.id, &mut spec, &parent).is_none());
            spec.options = hub.patch_preferences(json!({"provider_options": {(option): true}}))?.provider_options;
            let access = hub.attach_code_tool(&room.id, &mut spec, &parent).context("Code Mode access")?;
            let (_, key) = spec.mcp_servers[0].env[crate::computer::PLACE].split_once('/').context("bridge key")?;
            let reply = hub.code_tool_rpc(key, &list).await?.context("tools list")?;
            assert_eq!(reply["result"]["tools"][0]["name"], "run");
            let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "run", "arguments": {"program": "print(read_file('sample.txt'))"},
            }});
            let reply = hub.code_tool_rpc(key, &call).await?.context("tool run")?;
            let record = hub.code_runs(Some(&room.id), 1).pop().context("code run record")?;
            if crate::code_mode::os_isolation_available() {
                assert_eq!(reply["result"]["isError"], false, "{reply}");
                assert!(record.sandboxed && record.output.contains("sample for Code Mode"));
            } else {
                assert!(matches!(record.status, CodeStatus::Disabled) && record.output.is_empty());
            }
            drop(access);
            let refused = hub.code_tool_rpc(key, &call).await?.context("expired tool")?;
            assert_eq!(refused["result"]["isError"], true);
            hub.patch_preferences(json!({"provider_options": {(option): false}}))?;
            assert!(hub.code_tool_rpc(key, &list).await.is_err());
        }
        drop(hub);
        std::fs::remove_dir_all(data)?;
        Ok(())
    }
}
