use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Архитектура в заголовке ELF: x86-64 или AArch64.
const MACHINE: u8 = if cfg!(target_arch = "aarch64") { 183 } else { 62 };

pub(super) fn header(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF\x02\x01")
        && bytes.get(8..11) == Some(b"AI\x02")
        && bytes.get(18..20) == Some(&[MACHINE, 0])
}

fn validate(path: &Path) -> bool {
    let mut buf = [0; 20];
    path.is_absolute()
        && fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        && fs::File::open(path).and_then(|mut f| f.read_exact(&mut buf)).is_ok()
        && header(&buf)
}

pub(super) fn image() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let root = PathBuf::from(std::env::var_os("APPDIR")?);
    let exe = std::env::current_exe().ok()?;
    (exe == root.join("usr/bin/mecode") && validate(&path)).then_some(path)
}

// The caller has verified the version-bound signature, checked other windows
// and locked busy services. Write on the same filesystem for atomic replacement.
pub(super) fn replace(path: &Path, verified: &[u8]) -> Result<(), String> {
    if !header(verified) || !validate(path) {
        return Err("Требуется AppImage для этого компьютера".into());
    }
    let dir = path.parent().ok_or("Не найдена папка AppImage")?;
    super::guard::disk_space(dir, verified.len() as u64 + 64 * 1024 * 1024)?;
    let fail = |e| format!("Не удалось заменить AppImage. {e}");
    let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(fail)?;
    staged.write_all(verified).map_err(fail)?;
    let mode = path.metadata().map_err(fail)?.permissions().mode() & 0o777;
    staged.as_file().set_permissions(fs::Permissions::from_mode(mode)).map_err(fail)?;
    staged.as_file().sync_all().map_err(fail)?;
    staged.persist(path).map_err(|e| fail(e.error))?;
    Ok(())
}

#[test]
fn linux_replace_rejects_foreign_format_and_links() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Mecode.AppImage");
    let mut body = b"\x7fELF\x02\x01\x01\x00AI\x02\x00\x00\x00\x00\x00\x03\x00\x00\x00".to_vec();
    body[18] = MACHINE;
    let body = body.as_slice();
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(replace(&path, b"MZ").is_err());
    let link = tmp.path().join("other");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(replace(&link, body).is_err());
    assert_eq!(fs::read(&path).unwrap(), body);
    let mut next = body.to_vec();
    next.push(42);
    replace(&path, &next).unwrap();
    assert_eq!(fs::read(&path).unwrap(), next);
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o750);
}
