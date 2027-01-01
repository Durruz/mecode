//! Телефон со стороны приложения: файлы окна, команды, которые можно вызвать с телефона, и переключатель в настройках.
//!
//! Список команд короткий и явный. Терминал, установка программ, ключи, плагины с кодом и окна Windows остаются за
//! компьютером: телефон можно потерять, а у агентов на этом компьютере бывают права администратора.
use crate::fetch::{client, download, Asset};
use crate::*;
use mecode_server::{Commands, Files, Phone};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, State};

/// Программа туннеля: один файл со страницы выпусков Cloudflare, лицензия Apache 2.0. Сумма взята оттуда же.
#[cfg(all(windows, target_arch = "x86_64"))]
const CLOUDFLARED: Option<Asset> = Some(Asset {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-windows-amd64.exe",
    file: "cloudflared.exe",
    bytes: 56_006_800,
    sha256: "6957105acaf646bd45a85f651057bde93738a7124dc41d6324f8abfe530a7264",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const CLOUDFLARED: Option<Asset> = Some(Asset {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-amd64",
    file: "cloudflared",
    bytes: 40_733_367,
    sha256: "758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2",
});
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const CLOUDFLARED: Option<Asset> = Some(Asset {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-arm64",
    file: "cloudflared",
    bytes: 38_129_246,
    sha256: "4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947",
});
#[cfg(not(any(all(windows, target_arch = "x86_64"), all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
const CLOUDFLARED: Option<Asset> = None;

/// Когда человек последний раз двигал мышь или печатал в окне. Окно могло остаться открытым и без него.
static HERE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

#[tauri::command]
pub fn phone_here() {
    *HERE.lock().unwrap() = Some(std::time::Instant::now());
}

/// Сколько байт программы уже скачано. Ноль — сейчас ничего не скачивается.
static LOADED: AtomicU64 = AtomicU64::new(0);

pub fn files(app: AppHandle) -> Files {
    Arc::new(move |path| {
        let asset = app.asset_resolver().get(path.to_owned())?;
        // На незнакомый адрес Tauri отвечает главной страницей. Телефону нужен честный отказ.
        let page = path.ends_with(".html");
        (page || !asset.mime_type.starts_with("text/html")).then_some((asset.bytes, asset.mime_type))
    })
}

pub fn commands(app: AppHandle) -> Commands {
    Arc::new(move |command, args| {
        let app = app.clone();
        Box::pin(async move { run(&app, &command, Args(args)).await })
    })
}

struct Args(Value);

impl Args {
    fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        serde_json::from_value(self.0[name].clone()).map_err(|_| format!("Неверный параметр {name}"))
    }
}

async fn run(app: &AppHandle, command: &str, a: Args) -> Result<Value, String> {
    macro_rules! give {
        ($value:expr) => {
            serde_json::to_value($value).map_err(|e| e.to_string())
        };
    }
    let hub = || app.state::<Arc<Hub>>();
    let runs = || app.state::<Arc<workflows::WorkflowRuns>>();
    let reviews = || app.state::<run_review::ReviewStore>();
    let shelf = || app.state::<library::Library>();
    let main = || app.get_webview_window("main").ok_or("Откройте Mecode на компьютере");
    match command {
        "workspace_projects" => give!(workspace::workspace_projects(hub())),
        "workspace_ready_files" => give!(workspace::workspace_ready_files(hub(), a.get("roomId")?, a.get("paths")?).await?),
        "workspace_list" => give!(workspace::workspace_list(hub(), a.get("roomId")?, a.get("directory")?).await?),
        "workspace_read_text" => give!(workspace::workspace_read_text(hub(), a.get("roomId")?, a.get("path")?, a.get("compare")?).await?),
        "workspace_save_text" => give!(workspace::workspace_save_text(main()?, hub(), a.get("roomId")?, a.get("path")?, a.get("expected")?, a.get("text")?).await?),
        "highlight_code" => give!(code_preview::highlight_code(a.get("source")?, a.get("language")?).await),
        "workspace_git_status" => give!(workspace::workspace_git_status(hub(), a.get("roomId")?).await?),
        "workspace_git_diff" => give!(workspace::workspace_git_diff(
            hub(), a.get("roomId")?, a.get("path")?, a.get("revision")?, a.get("commit")?, a.get("includeWorking")?, a.get("review")?,
        ).await?),
        "workspace_git_overview" => give!(workspace::workspace_git_overview(hub(), a.get("roomId")?, a.get("base")?).await?),
        "workspace_git_commit" => give!(workspace::workspace_git_commit(hub(), a.get("roomId")?, a.get("revision")?).await?),
        "workspace_git_create_commit" => give!(workspace::workspace_git_create_commit(hub(), a.get("roomId")?, a.get("message")?, a.get("paths")?).await?),
        "workspace_git_push" => give!(workspace::workspace_git_push(hub(), a.get("roomId")?).await?),
        "workspace_git_switch" => give!(workspace::workspace_git_switch(hub(), a.get("roomId")?, a.get("branch")?, a.get("create")?).await?),
        "workspace_pr_status" => give!(workspace::workspace_pr_status(hub(), a.get("roomId")?).await?),
        "workspace_storage_list" => give!(workspace::workspace_storage_list(hub(), a.get("roomId")?).await?),
        "workspace_storage_read" => give!(workspace::workspace_storage_read(hub(), a.get("roomId")?, a.get("path")?).await?),
        "github_issues" => give!(github::github_issues(hub(), a.get("workspace")?).await?),
        "projects_list" => give!(projects::projects_list(app.state(), hub()).await?),
        "projects_rename" => give!(projects::projects_rename(app.state(), hub(), a.get("projectId")?, a.get("name")?).await?),
        "projects_move_room" => give!(projects::projects_move_room(hub(), a.get("roomId")?, a.get("workspace")?).await?),
        "project_files_list" => give!(project_files::project_files_list(app.state(), a.get("workspace")?)?),
        "project_links" => give!(project_links::project_links(a.get("workspace")?).await?),
        "project_map" => give!(brain::project_map(hub(), a.get("roomId")?).await?),
        "project_memory" => give!(brain::project_memory(hub(), a.get("roomId")?, a.get("query")?)?),
        "update_project_note" => give!(brain::update_project_note(hub(), a.get("change")?)?),
        "project_check" => give!(tasks::project_check(hub(), a.get("roomId")?, a.get("workspace")?, a.get("kind")?).await?),
        "tasks_overview" => give!(tasks::tasks_overview(hub(), a.get("compact")?)),
        "list_workflow_runs" => give!(workflows::list_workflow_runs(runs())?),
        "start_team" => give!(workflows::start_team(hub(), runs(), a.get("roomId")?, a.get("goal")?, a.get("mode")?, a.get("team")?, a.get("attachments")?).await?),
        "team_action" => give!(workflows::team::team_action(hub(), runs(), a.get("runId")?, a.get("action")?, a.get("index")?, a.get("payload")?).await?),
        "team_review" => give!(workflows::team::team_review(runs(), a.get("runId")?, a.get("index")?).await?),
        "team_live_files" => give!(workflows::team::team_live_files(runs(), a.get("runId")?).await?),
        "start_workflow" => give!(workflows::start_workflow(hub(), shelf(), runs(), a.get("workflowId")?, a.get("roomId")?, a.get("target")?)?),
        "cancel_workflow" => give!(workflows::cancel_workflow(hub(), runs(), a.get("runId")?).await?),
        "resume_workflow" => give!(workflows::resume_workflow(hub(), shelf(), runs(), a.get("runId")?, a.get("fromStep")?).await?),
        "run_review_context" => give!(run_review::context::run_review_context(hub(), reviews(), a.get("roomId")?)?),
        "run_review_note" => give!(run_review::run_review_note(reviews(), a.get("roomId")?, a.get("runId")?, a.get("note")?)?),
        "run_review_note_remove" => give!(run_review::run_review_note_remove(reviews(), a.get("roomId")?, a.get("id")?)?),
        "run_review_decide" => give!(run_review::run_review_decide(reviews(), a.get("roomId")?, a.get("runId")?, a.get("decision")?)?),
        "run_review_request" => give!(run_review::run_review_request(hub(), reviews(), a.get("roomId")?, a.get("runId")?).await?),
        "list_library" => give!(library::list_library(shelf(), a.get("query")?, a.get("kind")?)?),
        "automations_list" => give!(automations::automations_list(hub())?),
        "automations_save" => give!(automations::automations_save(hub(), a.get("entry")?)?),
        "automations_delete" => give!(automations::automations_delete(hub(), a.get("id")?)?),
        "automations_run_now" => give!(automations::automations_run_now(hub(), a.get("id")?)?),
        // Вывод команд агента виден и на телефоне, своего терминала там нет.
        "agent_terminal_read" => give!(terminal::agent_terminal_read(hub(), a.get("roomId")?, a.get("since")?)),
        "codex_request" => give!(codex_request(hub(), a.get("op")?).await?),
        "extensions_list" => give!(extensions::extensions_list(app.state()).await?),
        "ui_config_get" => give!(ui_config::ui_config_get(app.state()).await?),
        "ui_config_mtime" => give!(ui_config::ui_config_mtime(app.state())),
        "local_profiles" => give!(local_services::local_profiles(hub())),
        "machine_local" => give!(diagnostics::machine_local(hub()).await?),
        "resource_snapshot" => give!(monitor::resource_snapshot().await),
        "settings_version" => give!(settings::settings_version()),
        "speech_status" => give!(speech::speech_status(main()?, app.state())?),
        // Голос с телефона распознаёт компьютер.
        "speech_transcribe" => give!(speech::speech_transcribe(main()?, app.state(), a.get("model")?, a.get("language")?, a.get("audio")?).await?),
        "computer_stop" => give!(computer::computer_stop(hub())?),
        // Бот в Telegram молчит, пока человек работает в окне на компьютере.
        "person_here" => give!(HERE.lock().unwrap().is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(90))),
        "cli_accounts" => {
            let op: Value = a.get("op")?;
            // Посмотреть и переключить аккаунт можно, войти в новый — только на компьютере.
            if !matches!(op["action"].as_str(), Some("list" | "models" | "select" | "refresh" | "check" | "pin" | "continue")) {
                return Err(ELSEWHERE.into());
            }
            let agent = if a.get::<String>("provider")? == "codex" { mecode_core::AgentId::Codex } else { mecode_core::AgentId::Claude };
            hub().cli_accounts(agent, op).await.map_err(|e| e.to_string())
        }
        _ => Err(ELSEWHERE.into()),
    }
}

const ELSEWHERE: &str = "Это действие доступно на компьютере";

#[tauri::command]
pub fn phone_status(phone: State<'_, Arc<Phone>>) -> Value {
    let mut status = phone.status();
    if let (Some(asset), done @ 1..) = (CLOUDFLARED, LOADED.load(Ordering::Relaxed)) { status["loading"] = json!(done * 100 / asset.bytes); }
    if let Some(link) = status["telegram"]["link"].as_str().and_then(|link| squares(link).ok()) { status["telegram"]["qr"] = json!(link); }
    status
}

#[tauri::command]
pub async fn phone_telegram(phone: State<'_, Arc<Phone>>, action: String, token: Option<String>) -> Result<Value, String> {
    phone.telegram(&action, token.as_deref().unwrap_or_default()).await.map_err(|e| format!("{e:#}"))?;
    Ok(phone_status(phone))
}

/// Клетки QR-кода по строкам.
fn squares(text: &str) -> Result<Vec<Vec<bool>>, String> {
    let picture = qrcode::QrCode::new(text).map_err(|e| e.to_string())?;
    Ok(picture.to_colors().chunks(picture.width()).map(|row| row.iter().map(|c| *c == qrcode::Color::Dark).collect()).collect())
}

/// Программу ставит человек кнопкой. Она ложится в папку Mecode, поэтому прав администратора не нужно.
#[tauri::command]
pub async fn phone_install(hub: State<'_, Arc<Hub>>) -> Result<(), String> {
    let asset = CLOUDFLARED.ok_or("Для этой системы программы cloudflared нет. Установите её сами")?;
    if LOADED.swap(1, Ordering::SeqCst) > 0 { return Err("Загрузка уже идёт".into()); }
    let folder = hub.data_dir().join("phone");
    let done = async {
        std::fs::create_dir_all(&folder).map_err(|e| format!("Не удалось создать папку. {e}"))?;
        download(&client()?, &folder, &asset, &AtomicBool::new(false), |done| LOADED.store(done.max(1), Ordering::Relaxed)).await
    }.await;
    LOADED.store(0, Ordering::SeqCst);
    let program = done?;
    #[cfg(unix)]
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
    let _ = program;
    Ok(())
}

#[tauri::command]
pub async fn phone_switch(phone: State<'_, Arc<Phone>>, on: bool) -> Result<Value, String> {
    phone.switch(on).await.map_err(|e| format!("{e:#}"))
}

/// Адрес только для Dot и Duet: снаружи отвечает один MCP-сервер «Штаба». С телефона эта команда недоступна.
#[tauri::command]
pub async fn phone_agents(phone: State<'_, Arc<Phone>>, on: bool) -> Result<Value, String> {
    phone.open_agents(on).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn shtab_oauth(phone: State<'_, Arc<Phone>>, id: String, base: String, redirect: String) -> Result<Value, String> {
    phone.shtab_oauth(&id, &base, &redirect).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn phone_address(phone: State<'_, Arc<Phone>>, address: String) -> Result<Value, String> {
    phone.set_address(&address).await.map_err(|e| format!("{e:#}"))
}

/// Код на пять минут и QR со ссылкой, в которой он уже стоит.
#[tauri::command]
pub async fn phone_code(phone: State<'_, Arc<Phone>>) -> Result<Value, String> {
    let mut code = phone.code().await.map_err(|e| format!("{e:#}"))?;
    code["qr"] = json!(squares(code["url"].as_str().unwrap_or_default())?);
    Ok(code)
}
