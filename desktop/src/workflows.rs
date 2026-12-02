use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use mecode_core::hub::WorkflowOutcome;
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
    Completed,
    Failed,
    Canceled,
}

impl WorkflowStatus {
    fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkflowRun {
    id: String,
    workflow_id: String,
    title: String,
    room_id: String,
    workspace: PathBuf,
    target: AgentId,
    status: WorkflowStatus,
    completed_steps: usize,
    total_steps: usize,
    created_at: u64,
    updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

type ActiveRun = Arc<Mutex<WorkflowRun>>;

pub struct WorkflowRuns {
    directory: PathBuf,
    active: Mutex<HashMap<String, ActiveRun>>,
}

impl WorkflowRuns {
    pub fn new(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            active: Mutex::new(HashMap::new()),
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

    fn cancel(&self, hub: &Hub, run_id: &str) -> Result<WorkflowRun, String> {
        let current = self.active.lock().unwrap().get(run_id).cloned();
        if let Some(current) = current {
            let mut run = current.lock().unwrap();
            if run.status.active() {
                let completed = run.completed_steps;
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
        } else {
            Ok(run)
        }
    }

    async fn execute(
        &self,
        hub: &Arc<Hub>,
        active: &ActiveRun,
        steps: &[String],
    ) -> Result<(), String> {
        self.execute_from(hub, active, steps, 0).await
    }

    /// Выполняет шаги начиная с `start`: повтор с выбранного шага не трогает
    /// завершённые шаги.
    async fn execute_from(
        &self,
        hub: &Arc<Hub>,
        active: &ActiveRun,
        steps: &[String],
        start: usize,
    ) -> Result<(), String> {
        for (index, step) in steps.iter().enumerate().skip(start) {
            let turn = {
                let run = active.lock().unwrap();
                if !run.status.active() {
                    break;
                }
                hub.send_workflow_step(&run.room_id, step, run.target)
                    .map_err(|error| error.to_string())?
            };
            if turn.started.await.is_ok() {
                let mut run = active.lock().unwrap();
                if run.status.active() {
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
                    let status = if completed == steps.len() {
                        WorkflowStatus::Completed
                    } else {
                        WorkflowStatus::Queued
                    };
                    self.transition(&mut run, status, completed, None)?;
                }
                WorkflowOutcome::Failed(error) => {
                    self.transition(
                        &mut run,
                        WorkflowStatus::Failed,
                        index,
                        Some(format!("Шаг {}: {error}", index + 1)),
                    )?;
                    break;
                }
                WorkflowOutcome::Canceled => {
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

fn parse_steps(text: &str) -> Result<Vec<String>, String> {
    let mut steps = Vec::new();
    let mut step = String::new();
    for line in text.split_inclusive('\n') {
        if line.trim() == "---" {
            if step.trim().is_empty() {
                return Err("Между разделителями --- должен быть текст шага".into());
            }
            steps.push(step.trim().to_owned());
            step.clear();
        } else {
            step.push_str(line);
        }
    }
    if step.trim().is_empty() {
        return Err("Добавьте текст последнего шага".into());
    }
    steps.push(step.trim().to_owned());
    if steps.len() > MAX_STEPS {
        return Err(format!("В сценарии может быть до {MAX_STEPS} шагов"));
    }
    Ok(steps)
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
    let room = hub
        .create_workflow_room(&format!("Запуск · {title}"), &room_id, target)
        .map_err(|error| error.to_string())?;
    let timestamp = unix_time();
    let run = WorkflowRun {
        id: room.id.clone(),
        workflow_id,
        title,
        room_id: room.id,
        workspace: room.workspace,
        target,
        status: WorkflowStatus::Queued,
        completed_steps: 0,
        total_steps: steps.len(),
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
    let hub = hub.inner().clone();
    let workflows = workflows.inner().clone();
    let id = run.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = workflows.execute(&hub, &active, &steps).await {
            let mut state = active.lock().unwrap();
            if state.status.active() {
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
pub fn resume_workflow(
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
    let (title, text) = library.workflow(&run.workflow_id)?;
    let steps = parse_steps(&text)?;
    let start = resume_index(run.completed_steps, from_step, steps.len())?;
    let lock = workflows.lock_file(&run.id).and_then(|lock| {
        lock.lock()?;
        Ok(lock)
    });
    let lock = lock.map_err(|error| error.to_string())?;
    let mut state = WorkflowRun { title, total_steps: steps.len(), ..run }.clone();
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
pub fn cancel_workflow(
    hub: State<'_, Arc<Hub>>,
    workflows: State<'_, Arc<WorkflowRuns>>,
    run_id: String,
) -> Result<WorkflowRun, String> {
    workflows.cancel(&hub, &run_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiline_steps_and_rejects_empty_or_excess_steps() {
        assert_eq!(
            parse_steps("first\r\nline\r\n---\r\nsecond").unwrap(),
            ["first\r\nline", "second"]
        );
        assert!(parse_steps("---\nfirst").is_err());
        assert!(parse_steps("first\n---").is_err());
        let too_many = format!("{}last", "text\n---\n".repeat(MAX_STEPS));
        assert!(parse_steps(&too_many).is_err());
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
    fn active_run_lock_prevents_recovery_until_process_exits() {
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
            title: "Test run".into(),
            room_id: "run".into(),
            workspace: directory.clone(),
            target: AgentId::Claude,
            status: WorkflowStatus::Queued,
            completed_steps: 1,
            total_steps: 3,
            created_at: unix_time(),
            updated_at: unix_time(),
            error: None,
        };
        let lock = workflows.lock_file(&run.id).unwrap();
        lock.lock().unwrap();
        workflows.save(&run).unwrap();
        assert_eq!(workflows.list().unwrap()[0].status, WorkflowStatus::Queued);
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
