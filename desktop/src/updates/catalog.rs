use super::*;
use reqwest::{redirect::Policy, Client, Response};
use serde::Serialize;
use std::time::Duration;

const REPO: &str = "https://github.com/Durruz/mecode/releases";
const CATALOG: &str = "https://api.github.com/repos/Durruz/mecode/releases?per_page=100";
/// Имя сборки Linux, как его печатает `uname -m`.
const MACHINE: &str = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
const TARGET: &str = if cfg!(not(target_os = "linux")) {
    "windows-x86_64"
} else if cfg!(target_arch = "aarch64") {
    "linux-aarch64"
} else {
    "linux-x86_64"
};
pub(super) const MAX_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Release {
    pub version: String,
    date: String,
    notes: String,
    pub size: u64,
    pub signed: bool,
    pub preview: bool,
}

pub(super) fn version(text: &str) -> Result<Version, String> {
    let v = Version::parse(text).map_err(|_| "Некорректная версия выпуска")?;
    if v.to_string() != text || !v.build.is_empty() || text.len() > 64 {
        return Err("Неизвестный формат версии".into());
    }
    Ok(v)
}

fn package(v: &str) -> String {
    if cfg!(target_os = "linux") {
        format!("Mecode_{v}_{MACHINE}.AppImage")
    } else {
        format!("Mecode_{v}_x64-setup.exe")
    }
}

fn file_url(v: &str, name: &str) -> String {
    format!("{REPO}/download/v{v}/{name}")
}

fn allowed(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("Mecode/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !allowed(attempt.url()) {
                attempt.error("Unexpected release redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "Не удалось подготовить подключение к GitHub".into())
}

pub(super) async fn request(url: &str, timeout: u64) -> Result<Response, String> {
    let response = client()?
        .get(url)
        .timeout(Duration::from_secs(timeout))
        .send()
        .await
        .map_err(|_| "Нет связи с GitHub. Проверьте сеть и повторите попытку.")?;
    match response.status().as_u16() {
        200 => Ok(response),
        403 | 429 => Err("Достигнут лимит запросов GitHub. Повторите проверку позже.".into()),
        404 => Err("Файлы выпуска пока недоступны на GitHub.".into()),
        status => Err(format!(
            "GitHub вернул ошибку {status}. Повторите попытку позже."
        )),
    }
}

async fn get_json(url: &str, limit: usize) -> Result<Value, String> {
    let mut res = request(url, 20).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|_| "Соединение с GitHub прервано")?
    {
        if bytes.len() + chunk.len() > limit {
            return Err("Слишком большой ответ GitHub".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Не удалось прочитать данные выпуска".into())
}

fn parse_catalog(data: &Value) -> Result<Vec<Release>, String> {
    let mut releases = Vec::new();
    for row in data.as_array().ok_or("Недоступен список выпусков")? {
        if row["draft"] != false {
            continue;
        }
        let Some(tag) = row["tag_name"].as_str().and_then(|s| s.strip_prefix('v')) else {
            continue;
        };
        let Ok(v) = version(tag) else { continue };
        let Some(assets) = row["assets"].as_array() else {
            continue;
        };
        let size = |name: &str| {
            assets
                .iter()
                .find(|a| a["name"] == name && a["state"] == "uploaded")
                .and_then(|a| a["size"].as_u64())
                .unwrap_or_default()
        };
        let name = package(tag);
        let bytes = size(&name);
        if cfg!(target_os = "linux") && bytes == 0 { continue; }
        let preview = row["prerelease"] != false || !v.pre.is_empty();
        releases.push((
            v,
            Release {
                version: tag.into(),
                date: row["published_at"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect(),
                notes: row["body"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(5000)
                    .collect(),
                size: bytes,
                signed: (1..=MAX_BYTES).contains(&bytes)
                    && size("latest.json") > 0
                    && size(&format!("{name}.sig")) > 0,
                preview,
            },
        ));
    }
    releases.sort_by(|a, b| b.0.cmp(&a.0));
    if releases.is_empty() {
        return Err("Нет опубликованных версий Mecode".into());
    }
    Ok(releases.into_iter().map(|(_, r)| r).collect())
}

pub(super) async fn list() -> Result<Vec<Release>, String> {
    parse_catalog(&get_json(CATALOG, 4_000_000).await?)
}

// Only the fixed, versioned asset may be fetched. Discard all other manifest
// fields before handing the selected entry to Tauri (including other targets).
pub(super) fn manifest(data: &Value, v: &str) -> Result<Value, String> {
    version(v)?;
    let target = &data["platforms"][TARGET];
    let expected = file_url(v, &package(v));
    let signature = target["signature"].as_str().unwrap_or_default();
    if data["version"] != v || target["url"] != expected || !(48..=4096).contains(&signature.len())
    {
        return Err("Ошибочные данные обновления. Установка отменена.".into());
    }
    Ok(json!({"version":v, "platforms":{(TARGET):{"signature":signature,"url":expected}}}))
}

pub(super) async fn update<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    v: &str,
    rollback: bool,
) -> Result<Update, String> {
    let raw = get_json(&file_url(v, "latest.json"), 256 * 1024).await?;
    restore(app, &raw, v, rollback)
}

pub(super) fn restore<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    raw: &Value,
    v: &str,
    rollback: bool,
) -> Result<Update, String> {
    let mut builder = app.updater_builder().restart_after_install(true);
    if rollback {
        let expected = version(v)?;
        builder = builder.version_comparator(move |current, remote| {
            remote.version == expected && compatible(&current, &expected)
        });
    }
    builder
        .build()
        .map_err(|_| "Не удалось настроить обновление")?
        .restore_update(manifest(raw, v)?)
        .map_err(|_| "Повреждён манифест обновления")?
        .ok_or("Версия не подходит для обновления".into())
}

pub(super) fn compatible(current: &Version, previous: &Version) -> bool {
    // 0.10.1 is the first release with signed, version-bound Windows updates.
    current.major == 0
        && current.minor == 10
        && previous.major == 0
        && previous.minor == 10
        && previous.patch >= 1
        && previous < current
        && previous.pre.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_releases_are_numeric_and_unsigned_files_manual() {
        let data = json!([
            {"tag_name":"v0.9.19","draft":false,"prerelease":false,"assets":[]},
            {"tag_name":"v0.10.2","draft":true,"assets":[]},
            {"tag_name":"v0.10.1","draft":false,"prerelease":false,"assets":[
                {"name":package("0.10.1"),"size":400,"state":"uploaded"},
                {"name":format!("{}.sig", package("0.10.1")),"size":400,"state":"uploaded"},
                {"name":"latest.json","size":500,"state":"uploaded"}]},
            {"tag_name":"v0.11.0-beta.1","draft":false,"prerelease":true,"assets":[]},
            {"tag_name":"v../../test","draft":false,"assets":[]}
        ]);
        let list = parse_catalog(&data).unwrap();
        #[cfg(target_os = "linux")]
        {
            assert_eq!(list.len(), 1);
            assert!(list[0].signed);
            assert_eq!(list[0].version, "0.10.1");
            assert_eq!(package("0.10.1"), format!("Mecode_0.10.1_{MACHINE}.AppImage"));
        }
        #[cfg(not(target_os = "linux"))]
        {
        assert_eq!(list.len(), 3);
        assert!(list[0].preview && list[1].signed && !list[2].signed);
        assert_eq!(list[1].version, "0.10.1");
        }
        assert!(compatible(
            &version("0.10.3").unwrap(),
            &version("0.10.1").unwrap()
        ));
        assert!(!compatible(
            &version("0.11.0").unwrap(),
            &version("0.10.1").unwrap()
        ));
        assert!(!compatible(
            &version("0.10.1").unwrap(),
            &version("0.10.0").unwrap()
        ));
    }
    // Run after packaging with the exact same Tauri configuration and
    // verification path as a client. No installer is launched by this test.
    #[test]
    #[ignore = "requires a signed release in MECODE_VERIFY_RELEASE"]
    fn check_signed_release() {
        let path = std::path::PathBuf::from(std::env::var_os("MECODE_VERIFY_RELEASE").unwrap());
        let raw: Value =
            serde_json::from_slice(&std::fs::read(path.join("latest.json")).unwrap()).unwrap();
        let data = std::fs::read(path.join(package(CURRENT))).unwrap();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        context.config_mut().plugins = serde_json::from_value(config["plugins"].clone()).unwrap();
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        let update = restore(app.handle(), &raw, CURRENT, false).unwrap();
        update
            .verify(&data)
            .expect("signature and embedded release version");
        assert!(update.verify(&data[..data.len() - 1]).is_err());
        // Образы для Linux подписаны тем же ключом: проверяем их здесь же, раз выпуск готовится в Windows.
        for machine in ["x86_64", "aarch64"] {
            let Some(entry) = raw["platforms"].get(format!("linux-{machine}")) else { continue };
            let file = format!("Mecode_{CURRENT}_{machine}.AppImage");
            assert_eq!(entry["url"], json!(file_url(CURRENT, &file)));
            let mut linux = raw.clone();
            linux["platforms"][TARGET]["signature"] = entry["signature"].clone();
            restore(app.handle(), &linux, CURRENT, false).unwrap().verify(&std::fs::read(path.join(&file)).unwrap()).expect(&file);
        }
        let mut other = raw.clone();
        let next = "99.0.0";
        other["version"] = json!(next);
        other["platforms"][TARGET]["url"] = json!(file_url(next, &package(next)));
        let wrong = restore(app.handle(), &other, next, false).unwrap();
        assert!(wrong.verify(&data).is_err());
    }

    #[test]
    fn manifest_must_match_requested_target_and_exact_asset() {
        let v = "0.10.2";
        let mut raw = json!({"version":v,"platforms":{(TARGET):{"url":file_url(v,&package(v)),"signature":"s".repeat(150)}}});
        assert!(manifest(&raw, v).is_ok());
        assert!(manifest(&raw, "0.10.4").is_err());
        raw["platforms"][TARGET]["url"] = json!("https://example.org/update");
        assert!(manifest(&raw, v).is_err());
        assert!(!allowed(
            &"https://github.com.example.org/".parse().unwrap()
        ));
        assert!(!allowed(&"http://github.com/".parse().unwrap()));
    }
}
