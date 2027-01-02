use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use mecode_core::chat_mode::ChatMode;
use mecode_core::hub::{TeamState, WorkflowOutcome};
use mecode_core::{AgentId, Hub};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::library::Library;

const MAX_STEPS: usize = 20;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkflowStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Canceled,
}

impl WorkflowStatus {
    fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

/// Состояние отдельного шага сценария.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Canceled,
}

/// Шаг запуска: что уже сделано и где ошибка.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkflowStepState {
    pub index: usize,
    pub status: StepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn initial_steps(total: usize) -> Vec<WorkflowStepState> {
    (0..total)
        .map(|index| WorkflowStepState { index, status: StepStatus::Queued, error: None })
        .collect()
}

fn ensure_steps(run: &mut WorkflowRun, total: usize) {
    if run.steps.len() < total {
        run.steps.extend(
            (run.steps.len()..total)
                .map(|index| WorkflowStepState { index, status: StepStatus::Queued, error: None }),
        );
    }
    run.steps.truncate(total);
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkflowRun {
    id: String,
    workflow_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    team: Option<TeamPlan>,
    title: String,
    room_id: String,
    workspace: PathBuf,
    target: AgentId,
    status: WorkflowStatus,
    completed_steps: usize,
    total_steps: usize,
    #[serde(default)]
    steps: Vec<WorkflowStepState>,
    created_at: u64,
    updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

type ActiveRun = Arc<Mutex<WorkflowRun>>;

pub struct WorkflowRuns {
    directory: PathBuf,
    active: Mutex<HashMap<String, ActiveRun>>,
    /// Человек решил, что делать со сбоем, пока остальные работают: запуск просыпается и начинает шаг снова.
    wakes: Mutex<HashMap<String, Arc<tokio::sync::Notify>>>,
}

impl WorkflowRuns {
    pub(crate) fn update_guard(&self) -> Result<impl Drop + '_, String> {
        let active = self.active.try_lock().map_err(|_| "Обновляется очередь сценариев")?;
        if !active.is_empty() { return Err("Дождитесь завершения работы команды или сценария".into()); }
        Ok(active)
    }

    pub fn new(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            active: Mutex::new(HashMap::new()),
            wakes: Mutex::default(),
        })
    }

    fn lock_file(&self, run_id: &str) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(format!("{run_id}.lock")))
    }

    fn save(&self, run: &WorkflowRun) -> Result<(), String> {
        let temporary = self.directory.join(format!("{}.tmp", run.id));
        let mut writer =
            BufWriter::new(File::create(&temporary).map_err(|error| error.to_string())?);
        serde_json::to_writer_pretty(&mut writer, run).map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())?;
        writer
            .get_ref()
            .sync_all()
            .map_err(|error| error.to_string())?;
        drop(writer);
        fs::rename(temporary, self.directory.join(format!("{}.json", run.id)))
            .map_err(|error| error.to_string())
    }

    fn read(path: &Path) -> Result<WorkflowRun, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        let run: WorkflowRun = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| format!("Не удалось прочитать запуск: {error}"))?;
        if !run.id.is_empty()
            && run.id.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && path.file_stem().and_then(|stem| stem.to_str()) == Some(&run.id)
        {
            Ok(run)
        } else {
            Err("Повреждён идентификатор запуска".into())
        }
    }

    fn transition(
        &self,
        run: &mut WorkflowRun,
        status: WorkflowStatus,
        completed_steps: usize,
        error: Option<String>,
    ) -> Result<(), String> {
        let next = WorkflowRun {
            status,
            completed_steps,
            updated_at: unix_time(),
            error,
            ..run.clone()
        };
        self.save(&next)?;
        *run = next;
        Ok(())
    }

    fn list(&self) -> Result<Vec<WorkflowRun>, String> {
        let entries = fs::read_dir(&self.directory).map_err(|error| error.to_string())?;
        let mut history = Vec::new();
        for entry in entries {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let mut run = Self::read(&path)?;
            if run.status.active() {
                let lock = self.lock_file(&run.id).map_err(|error| error.to_string())?;
                match lock.try_lock() {
                    Ok(()) => {
                        // The worker may have finished after the first read.
                        run = Self::read(&path)?;
                        if run.status.active() {
                            team::interrupt(&mut run);
                            let completed = run.completed_steps;
                            self.transition(
                                &mut run,
                                WorkflowStatus::Failed,
                                completed,
                                Some("Запуск прерван закрытием приложения".into()),
                            )?;
                        }
                    }
                    Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(error)) => return Err(error.to_string()),
                }
            }
            history.push(run);
        }
        history.sort_by_key(|run| std::cmp::Reverse(run.created_at));
        Ok(history)
    }

    fn cancel(&self, hub: &Arc<Hub>, run_id: &str) -> Result<WorkflowRun, String> {
        let current = self.active.lock().unwrap().get(run_id).cloned();
        if let Some(current) = current {
            let mut run = current.lock().unwrap();
            if run.status.active() {
                let completed = run.completed_steps;
                team::stop_children(hub, &mut run);
                let result = self.transition(&mut run, WorkflowStatus::Canceled, completed, None);
                // Остановка важнее записи в журнал, если диск недоступен.
                run.status = WorkflowStatus::Canceled;
                let _ = hub.stop(&run.room_id);
                result?;
            }
            return Ok(run.clone());
        }

        let run = self
            .list()?
            .into_iter()
            .find(|run| run.id == run_id)
            .ok_or("Запуск не найден")?;
        if run.status.active() {
            Err("Остановите запуск в том экземпляре Mecode, из которого он был запущен".into())
        } else if run.status == WorkflowStatus::Paused {
            // На паузе никто не работает: «Закончить» только закрывает запуск.
            let (_lock, mut run) = self.locked_team(run_id)?;
            let completed = run.completed_steps;
            self.transition(&mut run, WorkflowStatus::Canceled, completed, None)?;
            team::report(hub, &run);
            Ok(run)
        } else {
            Ok(run)
        }
    }

    /// После перезапуска: команда оборвалась вместе с Mecode, а её могут ждать соседи на доске.
    pub fn settle(&self, hub: &Arc<Hub>) {
        let Ok(runs) = self.list() else { return };
        for (room, id) in hub.held_teams() {
            match runs.iter().find(|run| run.id == id) {
                Some(run) => team::report(hub, run),
                None => hub.team_state(&room, &id, TeamState::Cut),
            }
        }
    }

    async fn execute(
        &self,
        hub: &Arc<Hub>,
        active: &ActiveRun,
        steps: &[Step],
    ) -> Result<(), String> {
        self.execute_from(hub, active, steps, 0).await
    }

    /// Выполняет шаги начиная с `start`: повтор с выбранного шага не трогает
    /// завершённые шаги.
    async fn execute_from(
        &self,
        hub: &Arc<Hub>,
        active: &ActiveRun,
        steps: &[Step],
        start: usize,
    ) -> Result<(), String> {
        for (index, step) in steps.iter().enumerate().skip(start) {
            let turn = {
                let run = active.lock().unwrap();
                if !run.status.active() {
                    break;
                }
                let target = step.target.unwrap_or(run.target);
                hub.send_workflow_step(&run.room_id, &step.text, target)
                    .map_err(|error| error.to_string())?
            };
            if turn.started.await.is_ok() {
                let mut run = active.lock().unwrap();
                if run.status.active() {
                    if let Some(state) = run.steps.get_mut(index) {
                        state.status = StepStatus::Running;
                        state.error = None;
                    }
                    self.transition(&mut run, WorkflowStatus::Running, index, None)?;
                }
            }
            let outcome = turn
                .outcome
                .await
                .map_err(|_| "Агент завершился без статуса шага")?;
            let mut run = active.lock().unwrap();
            if !run.status.active() {
                break;
            }
            match outcome {
                WorkflowOutcome::Completed => {
                    let completed = index + 1;
                    if let Some(state) = run.steps.get_mut(index) {
                        state.status = StepStatus::Completed;
                        state.error = None;
                    }
                    let status = if completed == steps.len() {
                        WorkflowStatus::Completed
                    } else {
                        WorkflowStatus::Queued
                    };
                    self.transition(&mut run, status, completed, None)?;
                }
                WorkflowOutcome::Failed(error) => {
                    if let Some(state) = run.steps.get_mut(index) {
                        state.status = StepStatus::Failed;
                        state.error = Some(error.clone());
                    }
                    self.transition(
                        &mut run,
                        WorkflowStatus::Failed,
                        index,
                        Some(format!("Шаг {}: {error}", index + 1)),
                    )?;
                    break;
                }
                WorkflowOutcome::Canceled => {
                    if let Some(state) = run.steps.get_mut(index) {
                        state.status = StepStatus::Canceled;
                    }
                    self.transition(&mut run, WorkflowStatus::Canceled, index, None)?;
                    break;
                }
            }
        }
        Ok(())
    }
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Шаг сценария: текст и необязательный агент, если шаг начинается с `@claude`, `@codex` или `@acp`.
#[derive(Clone, Debug)]
struct Step {
    text: String,
    target: Option<AgentId>,
}

fn parse_step(raw: &str) -> Result<Step, String> {
    let trimmed = raw.trim();
    if matches!(trimmed.to_ascii_lowercase().as_str(), "@claude" | "@codex" | "@acp") {
        return Err("Шаг с упоминанием агента должен содержать текст".into());
    }
    let (target, text) = match trimmed.split_once(char::is_whitespace) {
        Some((head, rest)) => match head.to_ascii_lowercase().as_str() {
            "@claude" => (Some(AgentId::Claude), rest.trim()),
            "@codex" => (Some(AgentId::Codex), rest.trim()),
            "@acp" => (Some(AgentId::Acp), rest.trim()),
            _ => (None, trimmed),
        },
        None => (None, trimmed),
    };
    if text.is_empty() {
        return Err("Шаг с упоминанием агента должен содержать текст".into());
    }
    Ok(Step { text: text.to_owned(), target })
}

fn parse_steps(text: &str) -> Result<Vec<Step>, String> {
    let mut raw = Vec::new();
    let mut step = String::new();
    for line in text.split_inclusive('\n') {
        if line.trim() == "---" {
            if step.trim().is_empty() {
                return Err("Между разделителями --- должен быть текст шага".into());
            }
            raw.push(step.trim().to_owned());
            step.clear();
        } else {
            step.push_str(line);
        }
    }
    if step.trim().is_empty() {
        return Err("Добавьте текст последнего шага".into());
    }
    raw.push(step.trim().to_owned());
    if raw.len() > MAX_STEPS {
        return Err(format!("В сценарии может быть до {MAX_STEPS} шагов"));
    }
    raw.iter().map(|entry| parse_step(entry)).collect()
}

#[tauri::command]
pub fn start_workflow(
    hub: State<'_, Arc<Hub>>,
    library: State<'_, Library>,
    workflows: State<'_, Arc<WorkflowRuns>>,
    workflow_id: String,
    room_id: String,
    target: AgentId,
) -> Result<WorkflowRun, String> {
    let (title, text) = library.workflow(&workflow_id)?;
    let steps = parse_steps(&text)?;
    start_run(hub.inner(), workflows.inner(), room_id, RunPlan { workflow_id, title, target, steps, team: None })
}

/// Git и ожидание файлов не должны останавливать окно: такие команды работают в отдельном потоке.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

mod crew;
pub use crew::check_in_project;
pub mod team;
mod trouble;
mod team_git;
pub use team::TeamPlan;
#[cfg(test)]
use team::TeamTask;

/// Окно присылает задачу и режим чата, состав собирает ядро. `team` — готовый план, если его составили иначе.
#[tauri::command]
pub async fn start_team(hub: State<'_, Arc<Hub>>, workflows: State<'_, Arc<WorkflowRuns>>, room_id: String, goal: Option<String>,
                        mode: Option<ChatMode>, team: Option<TeamPlan>, attachments: Option<Vec<String>>) -> Result<WorkflowRun, String> {
    let (hub, workflows) = (hub.inner().clone(), workflows.inner().clone());
    apart(move || {
        let team = match team {
            Some(team) => team,
            None => TeamPlan::chosen(&hub, &room_id, goal.unwrap_or_default(), mode.as_ref())?,
        };
        begin_team(&hub, &workflows, room_id, team, &attachments.unwrap_or_default())
    }).await
}

/// Задание пришло по проводу доски: состав команды выбран в чате заранее.
pub fn start_team_by_wire(hub: &Arc<Hub>, workflows: &Arc<WorkflowRuns>, room_id: &str, goal: &str) -> Result<(), String> {
    let mode = hub.room(room_id).map_err(|e| e.to_string())?.room.mode;
    let team = TeamPlan::chosen(hub, room_id, goal.to_owned(), mode.as_ref())?;
    begin_team(hub, workflows, room_id.to_owned(), team, &[]).map(drop)
}

fn begin_team(hub: &Arc<Hub>, workflows: &Arc<WorkflowRuns>, room_id: String, mut team: TeamPlan, attachments: &[String]) -> Result<WorkflowRun, String> {
    team.reset_runtime();
    let steps = team.steps()?;
    let source = hub.room(&room_id).map_err(|e| e.to_string())?.room;
    if source.workflow || !source.workspace.is_dir() {
        return Err("Выберите обычный чат с доступной папкой проекта".into());
    }
    if team.isolated {
        workflows.sweep();
        let repo = team_git::Repo::open(&source.workspace, &workflows.stores())?;
        team.store = repo.store();
        team.base = repo.base(&workflows.trees())?;
        team.head = team.base.clone();
    }
    let providers = hub.providers();
    for (i, task) in team.tasks.iter().enumerate() {
        if !providers.iter().any(|p| p.id == task.target && p.enabled) {
            return Err(format!("Шаг {}: агент отключён или не настроен", i + 1));
        }
    }
    let goal = team.goal.trim().to_owned();
    team.attachments = hub.claim_uploads(&room_id, attachments).map_err(|e| e.to_string())?;
    let files = team.attachments.clone();
    let lead = team.tasks[0].target;
    team.linked = hub.board_materials(&room_id, lead);
    let title: String = team.goal.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(64).collect();
    let plan = RunPlan { workflow_id: String::new(), title, target: team.tasks[0].target, steps, team: Some(team) };
    let run = start_run(hub, workflows, room_id.clone(), plan)?;
    // Задача и карточка запуска стоят в том чате, где человек их попросил. Агентам этого чата они не уходят.
    let card = format!("Команда взялась за задачу.\n\n```mecode-team\n{}\n```", serde_json::json!({"run": run.id}));
    for (author, text, files) in [(mecode_core::Author::User, goal, files), (mecode_core::Author::System, card, Vec::new())] {
        if let Err(error) = hub.mode_message(&room_id, author, mecode_core::MessageKind::Pair, text, files) {
            eprintln!("Не удалось записать запуск команды в чат: {error}");
        }
    }
    hub.show_board_materials(&room_id, lead);
    Ok(run)
}

struct RunPlan {
    workflow_id: String,
    title: String,
    target: AgentId,
    steps: Vec<Step>,
    team: Option<TeamPlan>,
}

fn start_run(hub: &Arc<Hub>, workflows: &Arc<WorkflowRuns>, room_id: String, plan: RunPlan) -> Result<WorkflowRun, String> {
    let RunPlan { workflow_id, title, target, steps, team } = plan;
    let prefix = match &team {
        Some(plan) if plan.autopilot => "Автопилот",
        Some(_) => "Команда",
        None => "Запуск",
    };
    let room = hub
        .create_workflow_room(&format!("{prefix} · {title}"), &room_id, target, team.is_some())
        .map_err(|error| error.to_string())?;
    let timestamp = unix_time();
    let run = WorkflowRun {
        id: room.id.clone(),
        workflow_id,
        team,
        title,
        room_id: room.id,
        workspace: room.workspace,
        target,
        status: WorkflowStatus::Queued,
        completed_steps: 0,
        total_steps: steps.len(),
        steps: initial_steps(steps.len()),
        created_at: timestamp,
        updated_at: timestamp,
        error: None,
    };
    let lock = workflows.lock_file(&run.id).and_then(|lock| {
        lock.lock()?;
        Ok(lock)
    });
    let lock = lock
        .map_err(|error| error.to_string())
        .and_then(|lock| workflows.save(&run).map(|_| lock));
    let lock = match lock {
        Ok(lock) => lock,
        Err(error) => {
            let _ = hub.delete(&run.room_id);
            return Err(error);
        }
    };
    let active = Arc::new(Mutex::new(run.clone()));
    workflows
        .active
        .lock()
        .unwrap()
        .insert(run.id.clone(), active.clone());
    team::report(hub, &run);
    let (hub, workflows) = (hub.clone(), workflows.clone());
    let id = run.id.clone();
    tauri::async_runtime::spawn(async move {
        let is_team = active.lock().unwrap().team.is_some();
        let outcome = if is_team { workflows.execute_team(&hub, &active).await } else { workflows.execute(&hub, &active, &steps).await };
        if let Err(error) = outcome {
            let mut state = active.lock().unwrap();
            if state.status.active() {
                team::stop_children(&hub, &mut state);
                let _ = hub.stop(&state.room_id);
                let completed = state.completed_steps;
                if let Err(save_error) =
                    workflows.transition(&mut state, WorkflowStatus::Failed, completed, Some(error))
                {
                    eprintln!("Не удалось сохранить состояние запуска {id}: {save_error}");
                }
            }
        }
        workflows.active.lock().unwrap().remove(&id);
        drop(lock);
        let ended = active.lock().unwrap().clone();
        team::report(&hub, &ended);
    });
    Ok(run)
}

/// С какого шага продолжать: по умолчанию со следующего незавершённого.
fn resume_index(completed: usize, from_step: Option<usize>, total: usize) -> Result<usize, String> {
    let start = from_step.unwrap_or(completed);
    if start >= total {
        return Err(if from_step.is_some() {
            "Выбранный шаг вне сценария".into()
        } else {
            "Все шаги сценария уже выполнены".into()
        });
    }
    Ok(start)
}

#[tauri::command]
pub async fn resume_workflow(
    hub: State<'_, Arc<Hub>>,
    library: State<'_, Library>,
    workflows: State<'_, Arc<WorkflowRuns>>,
    run_id: String,
    from_step: Option<usize>,
) -> Result<WorkflowRun, String> {
    let run = workflows
        .list()?
        .into_iter()
        .find(|run| run.id == run_id)
        .ok_or("Запуск не найден")?;
    if run.status.active() {
        return Err("Запуск ещё идёт".into());
    }
    hub.room(&run.room_id)
        .map_err(|_| "Чат запуска удалён — повтор невозможен".to_string())?;
    if run.team.is_some() {
        if from_step.is_some() { return Err("Повтор команды доступен на доске".into()); }
        let (hub, workflows) = (hub.inner().clone(), workflows.inner().clone());
        return apart(move || workflows.resume_team(&hub, &run.id)).await;
    }
    let (title, steps) = {
        let (title, text) = library.workflow(&run.workflow_id)?;
        (title, parse_steps(&text)?)
    };
    let start = resume_index(run.completed_steps, from_step, steps.len())?;
    let lock = workflows.lock_file(&run.id).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Этот запуск уже выполняется")?;
    let current = WorkflowRuns::read(&workflows.directory.join(format!("{}.json", run.id)))?;
    if current.status != run.status || current.completed_steps != run.completed_steps || current.updated_at != run.updated_at {
        return Err("Запуск изменился, обновите доску".into());
    }
    let mut state = WorkflowRun { title, total_steps: steps.len(), ..run };
    ensure_steps(&mut state, steps.len());
    for step in &mut state.steps[start..] {
        step.status = StepStatus::Queued;
        step.error = None;
    }
    workflows.transition(&mut state, WorkflowStatus::Queued, start, None)?;
    let active = Arc::new(Mutex::new(state.clone()));
    workflows
        .active
        .lock()
        .unwrap()
        .insert(state.id.clone(), active.clone());
    let hub = hub.inner().clone();
    let workflows = workflows.inner().clone();
    let id = state.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = workflows.execute_from(&hub, &active, &steps, start).await {
            let mut run = active.lock().unwrap();
            if run.status.active() {
                let _ = hub.stop(&run.room_id);
                let completed = run.completed_steps;
                if let Err(save_error) =
                    workflows.transition(&mut run, WorkflowStatus::Failed, completed, Some(error))
                {
                    eprintln!("Не удалось сохранить состояние запуска {id}: {save_error}");
                }
            }
        }
        workflows.active.lock().unwrap().remove(&id);
        drop(lock);
    });
    Ok(state)
}

#[tauri::command]
pub fn list_workflow_runs(
    workflows: State<'_, Arc<WorkflowRuns>>,
) -> Result<Vec<WorkflowRun>, String> {
    workflows.list()
}

#[tauri::command]
pub async fn cancel_workflow(
    hub: State<'_, Arc<Hub>>,
    workflows: State<'_, Arc<WorkflowRuns>>,
    run_id: String,
) -> Result<WorkflowRun, String> {
    let (hub, workflows) = (hub.inner().clone(), workflows.inner().clone());
    apart(move || workflows.cancel(&hub, &run_id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_steps_use_explicit_targets_and_bounded_plan() {
        let mut team: TeamPlan = serde_json::from_value(serde_json::json!({"goal":"@codex\n---\nне новый шаг","tasks":[]})).unwrap();
        assert!(team.steps().is_err());
        team.tasks.push(serde_json::from_str::<TeamTask>(r#"{"role":"Ревью","target":"claude","instruction":"@acp проверь"}"#).unwrap());
        let tasks = team.steps().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].target, Some(AgentId::Claude));
        team.tasks = vec![team.tasks[0].clone(); 9];
        assert!(team.steps().is_err());
        team.tasks.truncate(2);
        team.tasks[1].instruction.clear();
        assert!(team.steps().is_err());
    }

    #[test]
    fn parses_multiline_steps_and_rejects_empty_or_excess_steps() {
        let parsed = parse_steps("first\r\nline\r\n---\r\nsecond").unwrap();
        assert_eq!(parsed.iter().map(|step| step.text.as_str()).collect::<Vec<_>>(), ["first\r\nline", "second"]);
        assert!(parsed.iter().all(|step| step.target.is_none()));
        assert!(parse_steps("---\nfirst").is_err());
        assert!(parse_steps("first\n---").is_err());
        let too_many = format!("{}last", "text\n---\n".repeat(MAX_STEPS));
        assert!(parse_steps(&too_many).is_err());
    }

    #[test]
    fn step_can_choose_another_agent_for_verification() {
        let steps = parse_steps("@codex проверь изменения\n---\n@claude исправь замечания\n---\nобычный шаг").unwrap();
        assert_eq!(steps[0].text, "проверь изменения");
        assert_eq!(steps[0].target, Some(AgentId::Codex));
        assert_eq!(steps[1].target, Some(AgentId::Claude));
        assert!(steps[2].target.is_none());
        assert!(parse_steps("@codex").is_err(), "нужен текст шага");
    }

    #[test]
    fn resume_starts_at_next_incomplete_step_or_requested_one() {
        assert_eq!(resume_index(2, None, 5).unwrap(), 2);
        assert_eq!(resume_index(0, Some(3), 5).unwrap(), 3);
        assert!(resume_index(5, None, 5).is_err(), "все шаги выполнены");
        assert!(resume_index(4, Some(5), 5).is_err(), "шаг вне сценария");
        assert!(resume_index(0, Some(9), 5).is_err());
    }

    #[test]
    fn step_states_survive_save_and_load() {
        let directory = std::env::temp_dir().join(format!(
            "mecode-workflow-steps-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let workflows = WorkflowRuns::new(directory.clone()).unwrap();
        let mut steps = initial_steps(2);
        steps[0].status = StepStatus::Completed;
        steps[1].status = StepStatus::Failed;
        steps[1].error = Some("тест упал".into());
        let run = WorkflowRun {
            id: "run".into(),
            workflow_id: "template".into(),
            team: None,
            title: "Test run".into(),
            room_id: "run".into(),
            workspace: directory.clone(),
            target: AgentId::Claude,
            status: WorkflowStatus::Failed,
            completed_steps: 1,
            total_steps: 2,
            steps,
            created_at: unix_time(),
            updated_at: unix_time(),
            error: None,
        };
        workflows.save(&run).unwrap();
        let loaded = workflows.list().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].steps[0].status, StepStatus::Completed);
        assert_eq!(loaded[0].steps[1].status, StepStatus::Failed);
        assert_eq!(loaded[0].steps[1].error.as_deref(), Some("тест упал"));
        fs::remove_file(directory.join("run.json")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn active_run_lock_prevents_recovery_until_released() {
        let directory = std::env::temp_dir().join(format!(
            "mecode-workflow-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let workflows = WorkflowRuns::new(directory.clone()).unwrap();
        let run = WorkflowRun {
            id: "run".into(),
            workflow_id: "template".into(),
            team: None,
            title: "Test run".into(),
            room_id: "run".into(),
            workspace: directory.clone(),
            target: AgentId::Claude,
            status: WorkflowStatus::Queued,
            completed_steps: 1,
            total_steps: 3,
            steps: initial_steps(3),
            created_at: unix_time(),
            updated_at: unix_time(),
            error: None,
        };
        let lock = workflows.lock_file(&run.id).unwrap();
        lock.lock().unwrap();
        workflows.save(&run).unwrap();
        assert_eq!(workflows.list().unwrap()[0].status, WorkflowStatus::Queued);
        // A fork in another test can briefly keep the file descriptor alive on Unix.
        lock.unlock().unwrap();
        drop(lock);
        let recovered = &workflows.list().unwrap()[0];
        assert_eq!(recovered.status, WorkflowStatus::Failed);
        assert_eq!(recovered.completed_steps, 1);
        assert_eq!(workflows.list().unwrap()[0].error, recovered.error);
        fs::remove_file(directory.join("run.json")).unwrap();
        fs::remove_file(directory.join("run.lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
