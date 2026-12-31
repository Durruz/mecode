use super::*;

pub(super) struct Install {
    manager: PathBuf,
    pub package: &'static str,
}

fn package(key: &str, manager: &str) -> Option<&'static str> {
    Some(match key {
        "git" => "git",
        "python" if manager == "pacman" => "python",
        "python" => "python3",
        "node" => "nodejs",
        "rg" => "ripgrep",
        "gh" if manager == "pacman" => "github-cli",
        "gh" => "gh",
        "go" if manager == "apt-get" => "golang-go",
        "go" => "go",
        "zip" if manager == "apt-get" => "p7zip-full",
        "java" if manager == "apt-get" => "default-jdk",
        "uv" if manager != "apt-get" => "uv",
        "rust" if manager == "pacman" => "rustup",
        _ => return None,
    })
}

pub(super) fn npm() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute()).map(|dir| dir.join("npm"))
        .find(|path| executable(path))
}

pub(super) fn plan(key: &str) -> Option<Install> {
    if matches!(key, "claude" | "codex") {
        let package = if key == "claude" { "@anthropic-ai/claude-code" } else { "@openai/codex" };
        return Some(Install { manager: npm()?, package });
    }
    if !executable(std::path::Path::new("/usr/bin/pkexec")) { return None; }
    for name in ["apt-get", "dnf", "pacman"] {
        let manager = PathBuf::from("/usr/bin").join(name);
        if executable(&manager) {
            return Some(Install { manager, package: package(key, name)? });
        }
    }
    None
}

pub(super) fn install(key: &str) -> Result<u32, String> {
    let plan = plan(key).ok_or("Установите программу через менеджер пакетов Linux. Для установки агентов нужен npm.")?;
    let mut cmd = if matches!(key, "claude" | "codex") {
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .ok_or("Не найдена домашняя папка")?;
        let mut npm = command(plan.manager);
        npm.current_dir(&home).args(["install", "--global", "--prefix"]).arg(home.join(".local"))
            .args(["--no-audit", "--no-fund", "--registry=https://registry.npmjs.org/"]);
        npm
    } else {
        let mut cmd = command("/usr/bin/pkexec".into());
        cmd.current_dir("/").arg(&plan.manager);
        if plan.manager.ends_with("pacman") {
            cmd.args(["-S", "--needed", "--noconfirm"]);
        } else {
            cmd.args(["install", "-y"]);
            if plan.manager.ends_with("apt-get") { cmd.arg("--no-remove"); }
        }
        cmd
    };
    cmd.arg(plan.package);
    if key == "node" { cmd.arg("npm"); }
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("Дождитесь завершения установки".into());
    }
    let status = cmd.stdout(Stdio::null()).status();
    INSTALLING.store(false, Ordering::Release);
    if status.map_err(|e| e.to_string())?.success() {
        Ok(0)
    } else {
        Err(format!("Не удалось установить пакет {}. Проверьте подключение и разрешения.", plan.package))
    }
}

#[test]
fn linux_package_list_is_fixed() {
    assert_eq!(package("gh", "pacman"), Some("github-cli"));
    assert_eq!(package("python", "apt-get"), Some("python3"));
    assert_eq!(package("rg", "dnf"), Some("ripgrep"));
    assert_eq!(package("--config", "apt-get"), None);
    assert_eq!(package("codex", "apt-get"), None);
}
