//! Расписания: хранение и планировщик живут в ядре (`mecode_core::automations`),
//! поэтому запуски идут, пока работает процесс Mecode, и доступны любому клиенту.
//! Здесь остаются только Tauri-команды, которые вызывает окно настроек.

use std::sync::Arc;

use mecode_core::automations::{Automation, AutomationDraft};
use mecode_core::Hub;
use tauri::State;

#[tauri::command]
pub fn automations_list(hub: State<'_, Arc<Hub>>) -> Result<Vec<Automation>, String> {
    hub.automations().map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub fn automations_save(hub: State<'_, Arc<Hub>>, entry: AutomationDraft) -> Result<Automation, String> {
    hub.save_automation(entry).map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub fn automations_delete(hub: State<'_, Arc<Hub>>, id: String) -> Result<(), String> {
    hub.delete_automation(&id).map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub fn automations_run_now(hub: State<'_, Arc<Hub>>, id: String) -> Result<Automation, String> {
    hub.run_automation_now(&id).map_err(|error| format!("{error:#}"))
}
