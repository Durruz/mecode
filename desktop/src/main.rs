#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::PathBuf;

use mecode_core::{Config, Hub};
use tauri::{Manager, WebviewWindowBuilder};

#[tauri::command]
async fn codex_request(hub: tauri::State<'_, std::sync::Arc<Hub>>, op: serde_json::Value)
    -> Result<serde_json::Value, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || hub.codex_request(op))
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Раздел «Оптимизация контекста»: экономия, длина инструкций проекта и замер запроса.
#[tauri::command]
async fn context_request(hub: tauri::State<'_, std::sync::Arc<Hub>>, op: serde_json::Value) -> Result<serde_json::Value, String> {
    let hub = hub.inner().clone();
    if op["action"] == "measure" {
        let agent = serde_json::from_value(op["agent"].clone()).map_err(|_| "Неизвестный агент")?;
        return hub.context_measure(agent).await.map_err(|e| format!("{e:#}"));
    }
    tauri::async_runtime::spawn_blocking(move || match op["action"].as_str() {
        Some("files") => hub.context_files(op["id"].as_str().unwrap_or_default()).map_err(|e| e.to_string()),
        Some("savings") => Ok(hub.context_savings()),
        _ => Err("Неизвестная операция".to_owned()),
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_chatgpt_desktop() -> Result<(), String> {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").ok_or("Не найден путь к Windows")?;
        std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
            .arg(r"shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!App")
            .spawn().map(|_| ()).map_err(|_| "Откройте ChatGPT через меню «Пуск».".to_owned())
    }
    #[cfg(not(windows))]
    settings::settings_open_url("https://chatgpt.com/")
}

#[tauri::command]
async fn cli_accounts(hub: tauri::State<'_, std::sync::Arc<Hub>>, provider: String, op: serde_json::Value,
    webview: tauri::Webview, on_login: Option<tauri::ipc::JavaScriptChannelId>)
    -> Result<serde_json::Value, String> {
    let agent = match provider.as_str() {
        "codex" => mecode_core::AgentId::Codex,
        "claude" => mecode_core::AgentId::Claude,
        _ => return Err("Неизвестный провайдер".into()),
    };
    if let Some(id) = on_login {
        let channel = id.channel_on(webview);
        let deliver = |url: &str, open: bool| channel.send(serde_json::json!({"url":url,"open":open})).is_ok();
        hub.cli_accounts_with_login(agent, op, Some(&deliver)).await.map_err(|e| e.to_string())
    } else {
        hub.cli_accounts(agent, op).await.map_err(|e| e.to_string())
    }
}

mod mcp_check;
mod chat_api;
mod cloud_agents;
mod computer;
mod fetch;
mod local_services;
mod local_runtime;
mod monitor;
mod code_preview;
#[cfg(windows)]
mod webview_memory;
mod diagnostics;
mod mobile;
mod attachments;
mod brain;
mod automations;
mod configs;
mod recovery;
mod extensions;
mod github;
mod library;
mod notifications;
mod phone;
mod preview;
mod project_files;
mod project_links;
mod projects;
mod run_review;
mod settings;
mod speech;
mod shtab;
mod shtab_calendar;
mod shtab_drive;
mod shtab_hooks;
#[cfg(target_os = "linux")]
mod linux_webview;
mod setup;
mod updates;
mod tasks;
mod terminal;
mod ui_config;
mod workflows;
mod workspace;

#[tauri::command]
async fn lan_status(lan: tauri::State<'_, mecode_server::Lan>) -> Result<mecode_server::LanStatus, String> {
    Ok(lan.status().await)
}

#[tauri::command]
async fn lan_switch(lan: tauri::State<'_, mecode_server::Lan>, enabled: bool) -> Result<mecode_server::LanStatus, String> {
    lan.toggle(enabled).await.map_err(|e| format!("{e:#}"))
}

/// Downloaded models and cloud sign-ins belong to this PC and stay out of the roaming profile.
fn local_root(app: &tauri::AppHandle, hub: &Hub, default_profile: bool) -> Result<PathBuf, String> {
    if default_profile {
        app.path().app_local_data_dir().map_err(|e| e.to_string())
    } else {
        Ok(hub.data_dir().to_path_buf())
    }
}

fn main() {
    if std::env::args().nth(1).as_deref()==Some("--shtab-hook"){shtab_hooks::forward();return;}
    // Так Mecode запускает агент: без окна, только посредник к управлению компьютером.
    if std::env::args().nth(1).as_deref() == Some(mecode_core::computer::BRIDGE) {
        std::process::exit(mecode_server::computer_bridge());
    }
    // Desktop launchers do not usually read the user's shell startup files.
    #[cfg(target_os = "linux")]
    setup::linux_path();
    let (data_dir_override, activation) = desktop_arguments().expect("invalid Mecode arguments");
    let builder = tauri::Builder::default();
    #[cfg(any(windows, target_os = "linux"))]
    let builder = if data_dir_override.is_none() {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let Some(window) = app.get_webview_window("main") else { return };
            let room = args.iter().skip(1)
                .find_map(|url| notifications::activation_room(&app.config().identifier, url));
            if let Some(id) = room {
                let encoded = serde_json::to_string(&id).expect("room ID");
                let _ = window.eval(format!(
                    "window.MECODE_OPEN_ROOM={encoded};window.dispatchEvent(new Event('mecode-open-room'));"
                ));
            }
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }))
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .on_window_event(|window, event| {
            if window.label() == shtab::LABEL {
                match event {
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. } => shtab::remember(window, false),
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed => shtab::remember(window, true),
                    _ => {}
                }
            }
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<local_runtime::Servers>().shutdown();
                if let Some(services) = window.app_handle().get_webview_window("services") {
                    let _ = services.destroy();
                }
                if let Some(strip) = window.app_handle().get_webview_window("computer") {
                    let _ = strip.destroy();
                }
                if let Some(extra) = window.app_handle().get_webview_window(shtab::LABEL) {
                    shtab::remember(&extra, true);
                    let _ = extra.destroy();
                }
                cloud_agents::close_all(window.app_handle());
            }
        })
        .manage(local_runtime::Servers::default())
        .manage(terminal::Terminals::default())
        .invoke_handler(tauri::generate_handler![
            cli_accounts,
            open_chatgpt_desktop,
            codex_request,
            context_request,
            attachments::attach_local_reference,
            #[cfg(target_os = "linux")]
            linux_webview::linux_file_paths,
            brain::project_map,
            brain::project_memory,
            brain::update_project_note,
            automations::automations_list,
            automations::automations_save,
            automations::automations_delete,
            automations::automations_run_now,
            mcp_check::check_mcp_server,
            extensions::extensions_set_commands,
            extensions::extensions_list,
            extensions::extensions_import_catalog,
            extensions::extensions_install,
            extensions::extensions_set_enabled,
            extensions::extensions_set_code_enabled,
            extensions::extensions_uninstall,
            extensions::extensions_run_action,
            recovery::recovery,
            configs::configs_check_export,
            configs::configs_export,
            configs::configs_preview,
            configs::configs_apply,
            configs::configs_rollback,
            ui_config::ui_config_get,
            ui_config::ui_config_mtime,
            ui_config::ui_config_save,
            ui_config::ui_config_rollback,
            ui_config::ui_config_reset,
            ui_config::ui_config_open,
            ui_config::ui_config_run,
            run_review::context::run_review_context,
            run_review::run_review_note,
            run_review::run_review_note_remove,
            run_review::run_review_decide,
            run_review::run_review_request,
            preview::preview_status,
            preview::preview_start,
            preview::preview_stop,
            preview::preview_open,
            tasks::tasks_overview,
            tasks::tasks_set_setup,
            tasks::tasks_prepare,
            tasks::project_check,
            project_files::project_files_list,
            project_files::project_file_add,
            project_files::project_file_remove,
            project_files::project_file_attach,
            library::list_library,
            library::save_library_entry,
            library::delete_library_entry,
            terminal::terminal_open,
            terminal::agent_terminal_read,
            terminal::terminal_read,
            terminal::terminal_write,
            terminal::terminal_resize,
            terminal::terminal_close,
            settings::settings_environment,
            settings::settings_notification_permission,
            notifications::show_windows_notification,
            settings::settings_open_url,
            settings::copy_login_link,
            settings::settings_version,
            setup::setup_inventory,
            setup::setup_tool,
            setup::harness::setup_update_harness,
            setup::essentials::setup_essentials,
            setup::essentials::setup_updates,
            setup::essentials::setup_essential,
            updates::updates_control,
            chat_api::chat_catalog,
            chat_api::chat_probe,
            chat_api::chat_check,
            chat_api::chat_save,
            settings::freehand_setup,
            settings::freehand_models,
            settings::claude_api_models,
            settings::claude_api_profile_models,
            settings::claude_api_check,
            settings::claude_api_save,
            settings::claude_api_profile_update,
            settings::claude_api_replace_key,
            workspace::workspace_projects,
            workspace::workspace_list,
            workspace::workspace_read_text,
            code_preview::highlight_code,
            workspace::workspace_save_text,
            workspace::workspace_git_status,
            workspace::workspace_git_diff,
            workspace::workspace_git_overview,
            workspace::workspace_git_commit,
            workspace::workspace_git_create_commit,
            workspace::workspace_git_push,
            workspace::workspace_git_switch,
            workspace::workspace_create_worktree,
            workspace::workspace_validate_branch_prefix,
            workspace::workspace_open_git_file,
            workspace::workspace_storage_list,
            workspace::workspace_storage_read,
            workspace::workspace_storage_open,
            workspace::workspace_open_app,
            workspace::workspace_reveal_file,
            workspace::workspace_ready_files,
            workspace::workspace_open_ready,
            workspace::workspace_save_copy,
            workspace::workspace_pr_status,
            phone::phone_status, phone::phone_here, phone::phone_install, phone::phone_switch, phone::phone_agents, phone::shtab_oauth, phone::phone_address, phone::phone_code, phone::phone_telegram,
            lan_status, lan_switch, mobile::lan_networks, mobile::lan_prepare, mobile::lan_qr,
            workspace::workspace_machine,
            workspace::workspace_set_keep_awake,
            projects::projects_list,
            projects::projects_register,
            projects::projects_rename,
            projects::projects_move_room,
            projects::projects_context_file,
            projects::projects_remove,
            workflows::start_team,
            workflows::team::team_action,
            workflows::team::team_review,
            workflows::team::team_live_files,
            workflows::start_workflow,
            workflows::list_workflow_runs,
            workflows::cancel_workflow,
            workflows::resume_workflow,
            github::github_issues,
            project_links::project_links,
            local_runtime::runtime_inventory,
            local_runtime::runtime_status,
            local_runtime::runtime_overview,
            local_runtime::runtime_manage,
            local_runtime::runtime_pick,
            local_services::open_local_services,
            local_services::local_profiles,
            local_services::local_archive,
            local_services::delete_connection,
            local_services::comfy_request,
            local_services::save_comfy_image,
            local_services::whisper_request,
            shtab_hooks::shtab_hooks,
            shtab_calendar::shtab_calendar,
            shtab_drive::shtab_drive,
            shtab::open_shtab,
            shtab::focus_shtab,
            shtab::return_shtab,
            shtab::shtab_open_room,
            shtab::shtab_open_cloud,
            shtab::shtab_mail,
            speech::speech_status,
            speech::speech_cloud_key,
            speech::speech_windows,
            speech::speech_claude_hold,
            speech::speech_claude_open,
            speech::speech_codex_offer,
            speech::speech_install,
            speech::speech_cancel,
            speech::speech_remove,
            speech::speech_transcribe,
            computer::computer_install,
            computer::computer_remove,
            computer::computer_stop,
            cloud_agents::cloud_forget,
            cloud_agents::cloud_agent_browser,
            cloud_agents::cloud_agent_embed,
            monitor::resource_snapshot,
            diagnostics::machine_local,
            diagnostics::trim_history,
        ])
        .setup(move |app| {
            #[cfg(windows)]
            notifications::set_app_user_model_id(&app.config().identifier);
            app.manage(notifications::DefaultProfile(data_dir_override.is_none()));
            let data_dir = data_dir_override.clone().unwrap_or_else(|| {
                let default = mecode_server::default_data_dir();
                if app.config().identifier == "dev.mecode.desktop" {
                    default
                } else {
                    default.with_file_name(&app.config().identifier)
                }
            });
            let config = Config::load_or_create(&data_dir)?;
            let hub = Hub::new(config, &data_dir)?;
            app.manage(hub.clone());
            recovery::schedule(&hub);
            app.manage(speech::Speech::new(
                local_root(app.handle(), &hub, data_dir_override.is_none())?.join("speech"),
            ));
            app.manage(extensions::Extensions::new(
                data_dir.join("extensions.json"),
            ));
            app.manage(ui_config::UiConfigStore::new(
                data_dir.join("ui-config.json"),
            ));
            app.manage(run_review::ReviewStore::new(
                data_dir.join("run-reviews.json"),
            ));
            app.manage(preview::PreviewManager::default());
            app.manage(project_files::ProjectFiles::new(&data_dir));
            app.manage(library::Library::new(data_dir.join("library.json")));
            let runs = std::sync::Arc::new(workflows::WorkflowRuns::new(data_dir.join("workflow-runs"))?);
            app.manage(runs.clone());
            let (wire_hub, wire_runs) = (std::sync::Arc::downgrade(&hub), runs.clone());
            let _ = hub.team_starter.set(Box::new(move |room, task| {
                let hub = wire_hub.upgrade().ok_or("Mecode закрывается")?;
                workflows::start_team_by_wire(&hub, &wire_runs, room, task)
            }));
            let _ = hub.goal_checker.set(Box::new(workflows::check_in_project));
            let held_runs = runs.clone();
            let team_hub = hub.clone();
            let teams = std::sync::Arc::new(move |id: &str, action: &str, index: Option<usize>| {
                runs.mobile(&team_hub, id, action, index)
            });
            app.manage(projects::Projects::new(data_dir.join("projects.json")));
            let (address, keys, lan, phone) =
                tauri::async_runtime::block_on(mecode_server::serve_desktop(
                    hub.clone(), workspace::mobile_review, teams, phone::files(app.handle().clone()), phone::commands(app.handle().clone()),
                ))?;
            if hub.shtab_hooks_enabled() {shtab_hooks::refresh_port(&hub,address.port())?;}
            app.manage(lan);
            app.manage(phone);
            app.manage(shtab::Access { api: format!("http://{address}"), keys: keys.clone() });

            let initial_room = activation
                .as_deref()
                .and_then(|url| notifications::activation_room(&app.config().identifier, url));
            let access = format!(
                "({})({}, {}, {});",
                include_str!("api_access.js").trim_end(),
                serde_json::json!(format!("http://{address}")),
                serde_json::to_string(&keys)?,
                serde_json::to_string(&initial_room)?
            );
            let mut window = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .initialization_script_for_all_frames(include_str!("browser_frame.js"))
                .initialization_script(access);
            #[cfg(target_os = "linux")]
            {
                window = window.initialization_script("window.MECODE_OS = 'linux';");
                // GTK may otherwise place the setup buttons below the visible work area.
                if let Ok(Some(monitor)) = app.primary_monitor() {
                    let size = monitor.work_area().size.to_logical::<f64>(monitor.scale_factor());
                    let config = &app.config().app.windows[0];
                    window = window.inner_size(
                        (size.width - 32.).clamp(config.min_width.unwrap_or(1.), config.width),
                        (size.height - 64.).clamp(config.min_height.unwrap_or(1.), config.height),
                    );
                }
            }
            if data_dir_override.is_some() {
                window = window.data_directory(data_dir.join("webview"));
            }
            // Диагностический запуск WebView2: аргументы задаются только
            // переменной окружения и не влияют на обычный старт.
            #[cfg(windows)]
            if let Ok(arguments) = std::env::var("MECODE_WEBVIEW2_ARGS") {
                if !arguments.trim().is_empty() {
                    window = window.additional_browser_args(&arguments);
                }
            }
            let _main_window = window.build()?;
            shtab::watch_minimized(&_main_window);
            #[cfg(target_os = "linux")]
            linux_webview::install(&_main_window, true)?;
            #[cfg(windows)]
            {
                attachments::install(&_main_window)?;
                webview_memory::install(&_main_window);
            }
            computer::watch(app.handle().clone(), hub.clone(), data_dir_override.is_some());
            {
                let background = hub.clone();
                tauri::async_runtime::spawn(async move {
                    background.recover_interrupted();
                    held_runs.settle(&background);
                    background.retention_loop().await
                });
            }
            {
                // Планировщик расписаний живёт в ядре: работает и без открытого окна.
                let scheduler = hub.clone();
                tauri::async_runtime::spawn(async move { scheduler.automation_loop().await });
            }
            tauri::async_runtime::spawn(async move { hub.poll_limits().await });
            Ok(())
        })
        .run(window_files(tauri::generate_context!()))
        .expect("failed to run Mecode");
}

/// В отладочной сборке `MECODE_TEST_UI` показывает файлы окна с диска: правку в desktop/ui видно без пересборки.
#[cfg(debug_assertions)]
fn window_files(mut context: tauri::Context) -> tauri::Context {
    use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
    struct Disk(PathBuf, Option<Box<dyn tauri::Assets<tauri::Wry>>>);
    impl tauri::Assets<tauri::Wry> for Disk {
        fn get(&self, key: &AssetKey) -> Option<std::borrow::Cow<'_, [u8]>> {
            std::fs::read(self.0.join(key.as_ref().trim_start_matches('/'))).ok().map(Into::into)
        }
        fn iter(&self) -> Box<AssetsIter<'_>> {
            self.1.as_ref().map_or_else(|| Box::new(std::iter::empty()) as Box<AssetsIter<'_>>, |built| built.iter())
        }
        fn csp_hashes(&self, path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
            self.1.as_ref().map_or_else(|| Box::new(std::iter::empty()) as Box<dyn Iterator<Item = CspHash<'_>> + '_>, |built| built.csp_hashes(path))
        }
    }
    if let Some(folder) = std::env::var_os("MECODE_TEST_UI").map(PathBuf::from) {
        let built = context.set_assets(Box::new(Disk(folder.clone(), None)));
        context.set_assets(Box::new(Disk(folder, Some(built))));
    }
    context
}

#[cfg(not(debug_assertions))]
fn window_files(context: tauri::Context) -> tauri::Context {
    context
}

fn desktop_arguments() -> std::io::Result<(Option<PathBuf>, Option<String>)> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => Ok((None, None)),
        [url] if url.to_str().is_some_and(|url| url.contains("://")) => {
            Ok((None, url.to_str().map(str::to_owned)))
        }
        [flag, path] | [flag, path, _] if flag == "--data-dir" && !path.is_empty() => Ok((
            Some(std::path::absolute(path)?),
            args.get(2).and_then(|url| url.to_str()).map(str::to_owned),
        )),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "usage: mecode [--data-dir PATH]",
        )),
    }
}
