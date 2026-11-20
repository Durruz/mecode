#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use mecode_core::{Config, Hub};
use tauri::{Manager, WebviewWindowBuilder};

mod automations;
mod extensions;
mod library;
mod settings;
mod terminal;
mod workflows;
mod workspace;
mod projects;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(terminal::Terminals::default())
        .invoke_handler(tauri::generate_handler![
            automations::automations_list,
            automations::automations_save,
            automations::automations_delete,
            automations::automations_run_now,
            extensions::extensions_list,
            extensions::extensions_import_catalog,
            extensions::extensions_install,
            extensions::extensions_set_enabled,
            library::list_library,
            library::save_library_entry,
            library::delete_library_entry,
            terminal::terminal_open,
            terminal::terminal_read,
            terminal::terminal_write,
            terminal::terminal_resize,
            terminal::terminal_close,
            settings::settings_environment,
            settings::settings_open_url,
            settings::settings_version,
            workspace::workspace_projects,
            workspace::workspace_list,
            workspace::workspace_read_text,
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
            workspace::workspace_pr_status,
            workspace::workspace_machine,
            workspace::workspace_set_keep_awake,
            projects::projects_list,
            projects::projects_register,
            projects::projects_rename,
            projects::projects_move_room,
            projects::projects_remove,
            workflows::start_workflow,
            workflows::list_workflow_runs,
            workflows::cancel_workflow,
        ])
        .setup(|app| {
            let data_dir = mecode_server::default_data_dir();
            let config = Config::load_or_create(&data_dir)?;
            let hub = Hub::new(config, &data_dir)?;
            app.manage(hub.clone());
            let automations = automations::Automations::new(data_dir.join("automations.json"));
            app.manage(automations.clone());
            app.manage(extensions::Extensions::new(
                data_dir.join("extensions.json"),
            ));
            app.manage(library::Library::new(data_dir.join("library.json")));
            app.manage(std::sync::Arc::new(workflows::WorkflowRuns::new(
                data_dir.join("workflow-runs"),
            )?));
            app.manage(projects::Projects::new(data_dir.join("projects.json")));
            let (address, _server) =
                tauri::async_runtime::block_on(mecode_server::serve(hub.clone(), 0))?;

            WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .initialization_script(format!("window.MECODE_API = 'http://{address}';"))
                .build()?;
            {
                let background = hub.clone();
                tauri::async_runtime::spawn(async move {
                    background.recover_interrupted();
                    background.retention_loop().await
                });
            }
            automations::start(hub.clone(), automations);
            tauri::async_runtime::spawn(async move { hub.poll_limits().await });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run Mecode");
}
