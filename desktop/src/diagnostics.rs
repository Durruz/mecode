//! Local resource samples only. No command lines, environment, paths or prompts.
use mecode_core::Hub;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn trim_history(hub: State<'_, Arc<Hub>>, preserve: Vec<String>) -> Value {
    hub.trim_history(&preserve)
}

#[cfg(windows)]
mod proc_tree {
    use super::*;
    use std::{
        collections::HashMap,
        mem::{size_of, zeroed},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
            },
        },
    };
    struct Sample {
        name: String,
        started: u64,
        ticks: u64,
        ram: usize,
    }
    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }
    fn sample() -> HashMap<u32, Sample> {
        let mut result = HashMap::new();
        // SAFETY: ToolHelp writes into a correctly sized local entry. The snapshot
        // and each successfully opened read-only handle are closed exactly once.
        unsafe {
            let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if handle == INVALID_HANDLE_VALUE {
                return result;
            }
            let mut entry: PROCESSENTRY32W = zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(handle, &mut entry);
            let mut children: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
            while ok != 0 {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                children
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push((entry.th32ProcessID, name));
                ok = Process32NextW(handle, &mut entry);
            }
            CloseHandle(handle);
            let mut stack = vec![(std::process::id(), String::from("Mecode"))];
            while let Some((pid, name)) = stack.pop() {
                if let Some(items) = children.remove(&pid) {
                    stack.extend(items);
                }
                let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
                if p.is_null() {
                    continue;
                }
                let (mut birth, mut end, mut kernel, mut user) = (
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                );
                let mut counters: PROCESS_MEMORY_COUNTERS = zeroed();
                let len = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                counters.cb = len;
                if GetProcessTimes(p, &mut birth, &mut end, &mut kernel, &mut user) != 0
                    && K32GetProcessMemoryInfo(p, &mut counters, len) != 0
                {
                    result.insert(
                        pid,
                        Sample {
                            name,
                            started: ticks(birth),
                            ticks: ticks(kernel) + ticks(user),
                            ram: counters.WorkingSetSize,
                        },
                    );
                }
                CloseHandle(p);
            }
        }
        result
    }
    pub(super) async fn read() -> Vec<Value> {
        let start = Instant::now();
        let before = sample();
        tokio::time::sleep(std::time::Duration::from_millis(380)).await;
        let after = sample();
        let cpus = std::thread::available_parallelism().map_or(1, usize::from) as f64;
        let total = start.elapsed().as_secs_f64() * 10_000_000.0 * cpus;
        let mut rows: Vec<_> = after.into_iter().collect();
        rows.sort_by_key(|(_, s)| std::cmp::Reverse(s.ram));
        rows.into_iter()
            .map(|(pid, s)| {
                let cpu = before
                    .get(&pid)
                    .filter(|p| p.started == s.started)
                    .map(|p| {
                        ((s.ticks.saturating_sub(p.ticks) as f64) * 1000.0 / total)
                            .min(1000.)
                            .round()
                            / 10.
                    });
                json!({"pid":pid,"name":s.name,"ram":s.ram,"cpu":cpu})
            })
            .collect()
    }
}

#[tauri::command]
pub async fn machine_local(hub: State<'_, Arc<Hub>>) -> Result<Value, String> {
    #[cfg(windows)]
    let processes = proc_tree::read().await;
    #[cfg(not(windows))]
    let processes = Vec::<Value>::new();
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"history":hub.history_stats(),"processes":processes}),
    )
}
