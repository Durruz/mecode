//! Opt-in smoke test. Uses only the installed Codex account metadata and model
//! catalog. Does not send a prompt, invoke login or print identifying fields.
use mecode_core::{AgentId, Config, Hub, agents::Adapter};
use serde_json::json;

#[tokio::test]
#[ignore = "requires an authenticated local Codex CLI"]
async fn installed_codex_profile_metadata() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("mecode-codex-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    let result = async {
        let config = Config::default();
        let hub = Hub::new(config.clone(), &dir)?;
        let models = Adapter::Codex.models(&config).await?;
        anyhow::ensure!(
            models.iter().any(|m| !m.id.is_empty()),
            "Empty model catalog"
        );
        let data = hub
            .cli_accounts(AgentId::Codex, json!({"action":"refresh","id":"main"}))
            .await?;
        assert_eq!(data["active"], "main");
        let windows = data["limits"]["windows"].as_array().expect("quota windows");
        assert!(windows.iter().all(|w| w["used_percent"].is_number()));
        for id in ["5h", "7d"] {
            anyhow::ensure!(windows.iter().any(|w| w["id"] == id), "Missing {id} quota");
        }
        println!("Codex catalog, 5h and weekly quotas OK");
        Ok(())
    }
    .await;
    std::fs::remove_dir_all(dir)?;
    result
}
