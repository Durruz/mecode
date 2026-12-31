//! `mecode` — запускает ядро и сервер, открывает интерфейс в браузере.
//!
//! Флаги: `--port <N>`, `--data-dir <путь>`, `--no-open`.

use mecode_core::{Config, Hub};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some(mecode_core::computer::BRIDGE) {
        std::process::exit(mecode_server::computer_bridge());
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut args = std::env::args().skip(1);
    let mut port = None;
    let mut data_dir = mecode_server::default_data_dir();
    let mut open = true;
    let mut public_origin = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()),
            "--data-dir" => data_dir = args.next().map(Into::into).unwrap_or(data_dir),
            "--no-open" => open = false,
            "--public-origin" => {
                let origin = args.next().ok_or_else(|| anyhow::anyhow!("Укажите HTTPS origin"))?;
                public_origin = Some(mecode_server::PublicOrigin::parse(&origin)?);
                open = false;
            }
            "-h" | "--help" => {
                println!("mecode [--port N] [--data-dir PATH] [--no-open] [--public-origin https://example.com]");
                return Ok(());
            }
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }

    let cfg = Config::load_or_create(&data_dir)?;
    let push = match (&public_origin, std::env::var_os("MECODE_WEB_PUSH_KEY_FILE")) {
        (Some(origin), Some(key_file)) => Some(mecode_server::WebPush::open(
            origin.as_str(),
            &data_dir,
            std::path::Path::new(&key_file),
        )?),
        _ => None,
    };
    let port = port.unwrap_or(cfg.port);
    let hub = Hub::new(cfg, &data_dir)?;
    hub.recover_interrupted();
    tokio::spawn(hub.clone().retention_loop());
    // Расписания работают в ядре даже без окна десктопа.
    tokio::spawn(hub.clone().automation_loop());
    let keys = mecode_server::ApiKeys::random();
    let (addr, server) = mecode_server::serve_web(hub, port, keys.clone(), public_origin, push).await?;
    let url = keys.link(addr);
    println!("Mecode: {url}");
    println!("Ссылка содержит ключ доступа и действует до перезапуска. Не пересылайте её.");
    println!("Данные и настройки: {}", data_dir.display());

    if open {
        #[cfg(windows)]
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&url).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }

    tokio::select! {
        _ = server => {}
        _ = tokio::signal::ctrl_c() => println!("Выход."),
    }
    Ok(())
}
