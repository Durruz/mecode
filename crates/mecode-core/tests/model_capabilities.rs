//! Only the model catalogs. This test never submits a turn or checks usage.
use mecode_core::{Config, Hub};

#[tokio::test]
#[ignore = "reads the installed CLI capability lists"]
async fn installed_capabilities() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("mecode-models-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    let result = async {
        let hub = Hub::new(Config::default(), &dir)?;
        let models = hub.models().await;
        for (provider, catalog) in [("Codex", models.codex), ("Claude Code", models.claude)] {
            anyhow::ensure!(!catalog.is_empty(), "Missing catalog for {provider}");
            for m in catalog {
                assert!(!m.efforts.iter().any(|e| e == "persistent"));
                if m.persistent {
                    assert!(m.id.is_empty() || m.id == "gpt-6.3-astra");
                }
                if !m.id.is_empty() {
                    println!(
                        "{provider} {} fast={} speed={} persistent={}",
                        m.id,
                        m.fast,
                        m.fast_speed.as_deref().unwrap_or("-"),
                        m.persistent
                    );
                }
            }
        }
        Ok(())
    }
    .await;
    std::fs::remove_dir_all(dir)?;
    result
}
