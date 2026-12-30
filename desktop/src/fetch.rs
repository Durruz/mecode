//! Downloads of fixed files: resumed after a broken connection and accepted only with the expected checksum.
use reqwest::{header::RANGE, Client, StatusCode};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(crate) struct Asset {
    pub(crate) url: &'static str,
    pub(crate) file: &'static str,
    pub(crate) bytes: u64,
    pub(crate) sha256: &'static str,
}
pub(crate) const CANCELLED: &str = "Отменено";

/// Only fixed HTTPS addresses. The total time is unlimited because some files are large.
pub(crate) fn client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "Не удалось создать клиент HTTP".into())
}

pub(crate) async fn download(
    client: &Client,
    root: &Path,
    asset: &Asset,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<PathBuf, String> {
    let target = root.join(asset.file);
    let part = root.join(format!("{}.part", asset.file));
    let disk = |e: std::io::Error| format!("Не удалось записать файл на диск. {e}");
    // A dropped connection continues from the same byte. Several attempts keep slow links usable.
    let mut failures = 0;
    loop {
        let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if have > asset.bytes {
            fs::remove_file(&part).map_err(disk)?;
            continue;
        }
        progress(have);
        if have == asset.bytes {
            break;
        }
        if stop.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        let attempt: Result<(), String> = async {
            let mut reply = client
                .get(asset.url)
                .header(RANGE, format!("bytes={have}-"))
                .send()
                .await
                .map_err(|_| "Нет связи с сервером загрузки.".to_string())?;
            let resumed = reply.status() == StatusCode::PARTIAL_CONTENT;
            if !resumed && reply.status() != StatusCode::OK {
                return Err(format!("Сервер загрузки вернул HTTP {}.", reply.status().as_u16()));
            }
            let mut file = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&part)
                .map_err(disk)?;
            let mut at = if resumed { have } else { 0 };
            loop {
                // Waiting for a chunk must not delay cancellation.
                let bytes = match tokio::time::timeout(Duration::from_millis(400), reply.chunk()).await {
                    Err(_) if stop.load(Ordering::SeqCst) => return Err(CANCELLED.into()),
                    Err(_) => continue,
                    Ok(chunk) => chunk.map_err(|_| "Загрузка прервалась.".to_string())?,
                };
                let Some(bytes) = bytes else { return Ok(()) };
                at += bytes.len() as u64;
                if at > asset.bytes {
                    return Err("Сервер вернул файл другого размера.".into());
                }
                file.write_all(&bytes).map_err(disk)?;
                progress(at);
                if stop.load(Ordering::SeqCst) {
                    return Err(CANCELLED.into());
                }
            }
        }
        .await;
        let now = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if now == asset.bytes {
            continue;
        }
        let error = attempt.err().unwrap_or_else(|| "Загрузка прервалась.".into());
        if error == CANCELLED {
            return Err(error);
        }
        failures = if now > have { 0 } else { failures + 1 };
        if failures >= 4 {
            return Err(format!("{error} Проверьте интернет и нажмите «Скачать» ещё раз, загрузка продолжится."));
        }
        for _ in 0..(failures + 1) * 5 {
            if stop.load(Ordering::SeqCst) {
                return Err(CANCELLED.into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let (check, expected) = (part.clone(), asset.sha256);
    let valid = tauri::async_runtime::spawn_blocking(move || {
        let mut hash = Sha256::new();
        let mut file = fs::File::open(check)?;
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok::<_, std::io::Error>(actual == expected)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(disk)?;
    if !valid {
        fs::remove_file(&part).map_err(disk)?;
        return Err("Контрольная сумма файла не совпала, файл удалён. Повторите загрузку.".into());
    }
    if target.exists() {
        fs::remove_file(&target).map_err(disk)?;
    }
    fs::rename(&part, &target).map_err(disk)?;
    Ok(target)
}

/// A console program started from a window must not flash a console.
pub(crate) fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}
