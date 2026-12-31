//! Ключи служб: в Windows диспетчер учётных данных, в Linux файл, который читает только хозяин.
//!
//! Имя записи привязано к папке данных: проверка на отдельном профиле не затрагивает настоящий ключ.
use std::path::Path;

#[cfg(windows)]
fn target(service: &str, data_dir: &Path) -> Vec<u16> {
    use sha2::{Digest, Sha256};
    let space = if cfg!(test) { "MecodeTest" } else { "Mecode" };
    let profile = Sha256::digest(data_dir.to_string_lossy().to_lowercase().as_bytes());
    format!("{space}/{service}/{profile:x}").encode_utf16().chain([0]).collect()
}

#[cfg(windows)]
pub fn save(service: &str, data_dir: &Path, value: &str) -> anyhow::Result<()> {
    crate::agents::claude_api::ClaudeApi::write_key(target(service, data_dir), value)
}

#[cfg(windows)]
pub fn load(service: &str, data_dir: &Path) -> Option<String> {
    crate::agents::claude_api::ClaudeApi::read_key(&target(service, data_dir)).ok()
}

#[cfg(windows)]
pub fn forget(service: &str, data_dir: &Path) {
    use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
    unsafe { CredDeleteW(target(service, data_dir).as_ptr(), CRED_TYPE_GENERIC, 0) };
}

#[cfg(unix)]
fn file(service: &str, data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(format!("key-{}", service.to_lowercase()))
}

#[cfg(unix)]
pub fn save(service: &str, data_dir: &Path, value: &str) -> anyhow::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(data_dir)?;
    forget(service, data_dir);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file(service, data_dir))?.write_all(value.as_bytes())?;
    Ok(())
}

#[cfg(unix)]
pub fn load(service: &str, data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(file(service, data_dir)).ok()
}

#[cfg(unix)]
pub fn forget(service: &str, data_dir: &Path) {
    let _ = std::fs::remove_file(file(service, data_dir));
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_key_belongs_to_one_profile() {
        let (one, two) = (std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()), std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        super::save("Проверка", &one, "ключ").unwrap();
        assert_eq!(super::load("Проверка", &one).as_deref(), Some("ключ"));
        assert_eq!(super::load("Проверка", &two), None);
        super::forget("Проверка", &one);
        assert_eq!(super::load("Проверка", &one), None);
        let _ = std::fs::remove_dir_all(one);
    }
}
