//! Адреса проекта для меню «Проект»: репозиторий на GitHub и сайт. Папку только читаем, в сеть не ходим.

use std::path::{Path, PathBuf};
use std::process::Command;

use mecode_core::github::parse_remote;
use mecode_core::process::quiet;
use serde::Serialize;
use tauri::Url;

/// Папка чата бывает общей для нескольких проектов: тогда репозитории лежат на уровень ниже.
const MAX_REPOSITORIES: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Repository {
    name: String,
    url: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProjectLinks {
    repositories: Vec<Repository>,
    site: Option<String>,
}

#[tauri::command]
pub async fn project_links(workspace: PathBuf) -> Result<ProjectLinks, String> {
    if !workspace.is_absolute() {
        return Err("Рабочая папка недоступна".into());
    }
    tauri::async_runtime::spawn_blocking(move || find(&workspace)).await.map_err(|_| "Не удалось прочитать папку проекта".into())
}

fn find(root: &Path) -> ProjectLinks {
    let mut links = ProjectLinks::default();
    for folder in repositories(root) {
        let owner = remote(&folder);
        if let Some((owner, name)) = &owner {
            let found = Repository { name: format!("{owner}/{name}"), url: format!("https://github.com/{owner}/{name}") };
            // Рабочие копии одного репозитория — это один адрес.
            if !links.repositories.iter().any(|known| known.name.eq_ignore_ascii_case(&found.name)) {
                links.repositories.push(found);
            }
        }
        if links.site.is_none() {
            links.site = site(&folder, owner.as_ref());
        }
    }
    links
}

fn repositories(root: &Path) -> Vec<PathBuf> {
    if root.join(".git").exists() || git(root, &["rev-parse", "--git-dir"]).is_some() {
        return vec![root.to_path_buf()];
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten()
        .map(|entry| entry.path()).filter(|path| path.join(".git").exists()).collect();
    folders.sort();
    folders.truncate(MAX_REPOSITORIES);
    // Сайт бывает и у папки без Git.
    folders.insert(0, root.to_path_buf());
    folders
}

fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    let output = quiet(Command::new("git").arg("-C").arg(folder)).args(arguments).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `origin`, а если он ведёт не на GitHub — первый подходящий.
fn remote(folder: &Path) -> Option<(String, String)> {
    let listed = git(folder, &["config", "--get-regexp", r"^remote\..*\.url$"])?;
    let mut rows: Vec<(&str, &str)> = listed.lines().filter_map(|line| line.split_once(' ')).collect();
    rows.sort_by_key(|(key, _)| *key != "remote.origin.url");
    rows.into_iter().find_map(|(_, url)| parse_remote(url))
}

fn site(folder: &Path, owner: Option<&(String, String)>) -> Option<String> {
    homepage(folder).or_else(|| ["CNAME", "docs/CNAME", "public/CNAME", "static/CNAME"].iter()
        .find_map(|name| domain(&std::fs::read_to_string(folder.join(name)).ok()?)))
        .or_else(|| {
            let (owner, name) = owner?;
            let branch = ["refs/remotes/origin/gh-pages", "refs/heads/gh-pages"].into_iter()
                .find(|branch| git(folder, &["show-ref", "--verify", branch]).is_some())?;
            if let Some(own) = git(folder, &["show", &format!("{branch}:CNAME")]).and_then(|text| domain(&text)) {
                return Some(own);
            }
            let host = format!("{}.github.io", owner.to_lowercase());
            Some(if name.eq_ignore_ascii_case(&host) { format!("https://{host}/") } else { format!("https://{host}/{name}/") })
        })
}

/// В `homepage` часто пишут сам репозиторий: сайтом он не считается.
fn homepage(folder: &Path) -> Option<String> {
    let package: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("package.json")).ok()?).ok()?;
    let url = Url::parse(package.get("homepage")?.as_str()?.trim()).ok()?;
    let host = url.host_str()?;
    (matches!(url.scheme(), "http" | "https") && url.password().is_none() && url.username().is_empty()
        && !matches!(host, "github.com" | "www.github.com" | "npmjs.com" | "www.npmjs.com")).then(|| url.to_string())
}

fn domain(text: &str) -> Option<String> {
    let name = text.lines().next()?.trim();
    let valid = name.contains('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    valid.then(|| format!("https://{name}/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("mecode-links-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn repository(&self, name: &str, remotes: &[(&str, &str)]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).unwrap();
            git(&path, &["init", "-q"]).unwrap();
            for (remote, url) in remotes { git(&path, &["remote", "add", remote, url]).unwrap(); }
            path
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn github_comes_from_the_folder_even_when_origin_leads_elsewhere() {
        let folder = Folder::new();
        assert_eq!(find(&folder.0), ProjectLinks::default(), "в пустой папке искать нечего");
        let path = folder.repository("app", &[("origin", "https://gitlab.com/me/app.git"), ("hub", "git@github.com:Me/app.git")]);
        assert_eq!(find(&path).repositories, [Repository { name: "Me/app".into(), url: "https://github.com/Me/app".into() }]);
        assert_eq!(find(&path).site, None);
    }

    #[test]
    fn common_folder_shows_each_repository_once() {
        let folder = Folder::new();
        for name in ["app", "app copy"] { folder.repository(name, &[("origin", "https://github.com/me/app")]); }
        folder.repository("site", &[("origin", "https://github.com/me/site.git")]);
        folder.repository("lab", &[]);
        let names: Vec<_> = find(&folder.0).repositories.into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["me/app", "me/site"]);
    }

    #[test]
    fn site_comes_from_the_project_and_not_from_its_repository_page() {
        let folder = Folder::new();
        let path = folder.repository("app", &[("origin", "https://github.com/Me/app")]);
        let homepage = |url: &str| std::fs::write(path.join("package.json"), serde_json::json!({"homepage": url}).to_string()).unwrap();
        homepage("https://github.com/Me/app#readme");
        assert_eq!(find(&path).site, None);
        for args in [&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "x"][..], &["branch", "gh-pages"][..]] {
            git(&path, args).unwrap();
        }
        assert_eq!(find(&path).site.as_deref(), Some("https://me.github.io/app/"));
        std::fs::write(path.join("CNAME"), "app.example.com\n").unwrap();
        assert_eq!(find(&path).site.as_deref(), Some("https://app.example.com/"));
        homepage("https://example.org/start");
        assert_eq!(find(&path).site.as_deref(), Some("https://example.org/start"));
        for bad in ["javascript:alert(1)", "https://user:pass@example.org", "file:///C:/x"] {
            homepage(bad);
            assert_eq!(find(&path).site.as_deref(), Some("https://app.example.com/"), "{bad}");
        }
    }
}
