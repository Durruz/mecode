//! Local resource samples only. No command lines, environment, paths or prompts.
use mecode_core::Hub;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub fn trim_history(hub: State<'_, Arc<Hub>>, preserve: Vec<String>) -> Value {
    hub.trim_history(&preserve)
}

#[cfg(any(windows, target_os = "linux"))]
mod proc_tree {
    use super::*;
    use std::{
        collections::HashMap,

        time::Instant,
    };
    #[cfg(windows)]
    use std::mem::{size_of, zeroed};
    #[cfg(windows)]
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
    #[cfg(windows)]
    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }
    #[cfg(windows)]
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
    #[cfg(target_os = "linux")]
    fn sample() -> HashMap<u32, Sample> {
        use nix::unistd::{sysconf, SysconfVar};
        let mut result = HashMap::new();
        let mut children = HashMap::<u32, Vec<(u32, Sample)>>::new();
        let Some(page) = sysconf(SysconfVar::PAGE_SIZE).ok().flatten() else { return result };
        let Some(hz) = sysconf(SysconfVar::CLK_TCK).ok().flatten() else { return result };
        let Ok(entries) = std::fs::read_dir("/proc") else { return result };
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
            // comm can contain spaces and closing parentheses. Numbers start after field 3.
            let Some((head, tail)) = stat.rsplit_once(") ") else { continue };
            let Some((_, name)) = head.split_once('(') else { continue };
            let fields: Vec<_> = tail.split_whitespace().take(22).collect();
            let field = |n: usize| fields.get(n - 3)?.parse::<u64>().ok();
            let (Some(parent), Some(user), Some(system), Some(started), Some(rss)) =
                (field(4), field(14), field(15), field(22), field(24)) else { continue };
            children.entry(parent as u32).or_default().push((pid, Sample {
                name: name.into(),
                started,
                ticks: (user + system).saturating_mul(10_000_000) / hz as u64,
                ram: rss as usize * page as usize,
            }));
        }
        let root = std::process::id();
        let mut stack = vec![root];
        for entries in children.values_mut() {
            if let Some(i) = entries.iter().position(|(id,_)| *id == root) {
                result.insert(root, entries.swap_remove(i).1);
                break;
            }
        }
        while let Some(parent) = stack.pop() {
            for (pid, data) in children.remove(&parent).unwrap_or_default() {
                result.insert(pid, data);
                stack.push(pid);
            }
        }
        result
    }

    pub(super) async fn read() -> Vec<Process> {
        let start = Instant::now();
        let before = sample();
        tokio::time::sleep(std::time::Duration::from_millis(380)).await;
        let after = sample();
        let cpus = std::thread::available_parallelism().map_or(1, usize::from) as f64;
        let total = start.elapsed().as_secs_f64() * 10_000_000.0 * cpus;
        after
            .into_iter()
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
                Process { pid, name: s.name, ram: s.ram as u64, cpu }
            })
            .collect()
    }
}

#[tauri::command]
pub async fn machine_local(hub: State<'_, Arc<Hub>>) -> Result<Value, String> {
    #[cfg(any(windows, target_os = "linux"))]
    let processes = proc_tree::read().await;
    #[cfg(not(any(windows, target_os = "linux")))]
    let processes = Vec::<Process>::new();
    let programs = programs(&processes);
    let ram: u64 = processes.iter().map(|p| p.ram).sum();
    let cpu: f64 = processes.iter().filter_map(|p| p.cpu).sum();
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"), "history": hub.history_stats(), "count": processes.len(),
        "ram": ram, "cpu": tenths(cpu), "programs": programs,
    }))
}

struct Process {
    pid: u32,
    name: String,
    ram: u64,
    /// Доля всего процессора в процентах. У только что запущенного её ещё нет.
    cpu: Option<f64>,
}

fn tenths(value: f64) -> f64 {
    (value * 10.).round() / 10.
}

/// Как программа называется для человека.
fn title(name: &str) -> &str {
    let file = match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".exe") => &name[..at],
        _ => name,
    };
    match file.to_ascii_lowercase().as_str() {
        "msedgewebview2" => "Окно (WebView2)",
        // Linux обрезает имена процессов до 15 букв.
        webkit if webkit.starts_with("webkit") => "Окно (WebKit)",
        "claude" => "Claude Code",
        "codex" => "Codex",
        "node" => "Node.js",
        "conhost" | "openconsole" => "Консоль Windows",
        "powershell" | "pwsh" => "PowerShell",
        "git" => "Git",
        "bash" | "sh" => "Bash",
        _ => file,
    }
}

/// Одинаковые процессы одной строкой, самые тяжёлые сверху.
fn programs(processes: &[Process]) -> Vec<Value> {
    let mut groups: Vec<(&str, Vec<&Process>)> = Vec::new();
    for process in processes {
        let title = title(&process.name);
        match groups.iter_mut().find(|(name, _)| *name == title) {
            Some((_, list)) => list.push(process),
            None => groups.push((title, vec![process])),
        }
    }
    let ram = |list: &[&Process]| list.iter().map(|p| p.ram).sum::<u64>();
    groups.sort_by_key(|(_, list)| std::cmp::Reverse(ram(list)));
    groups
        .into_iter()
        .map(|(name, mut list)| {
            list.sort_by_key(|p| std::cmp::Reverse(p.ram));
            let cpu: f64 = list.iter().filter_map(|p| p.cpu).sum();
            json!({
                "name": name, "ram": ram(&list), "cpu": tenths(cpu),
                "processes": list.iter().map(|p| json!({"pid": p.pid, "ram": p.ram, "cpu": p.cpu})).collect::<Vec<_>>(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_programs_make_one_row_and_the_heaviest_goes_first() {
        let process = |pid, name: &str, ram, cpu| Process { pid, name: name.into(), ram, cpu };
        let rows = programs(&[
            process(1, "Mecode", 90, Some(0.4)),
            process(2, "msedgewebview2.exe", 60, Some(1.2)),
            process(3, "msedgewebview2.exe", 80, None),
            process(4, "CLAUDE.EXE", 10, Some(0.)),
        ]);
        let names: Vec<_> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Окно (WebView2)", "Mecode", "Claude Code"]);
        assert_eq!((rows[0]["ram"].as_u64(), rows[0]["cpu"].as_f64()), (Some(140), Some(1.2)));
        assert_eq!(rows[0]["processes"][0]["pid"], 3, "внутри строки тяжёлые тоже сверху");
        assert!(rows[0]["processes"][0]["cpu"].is_null());
        assert!(programs(&[]).is_empty());
        assert_eq!(title("WebKitWebProces"), "Окно (WebKit)");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_processes_belong_to_mecode() {
        let processes = proc_tree::read().await;
        let own = processes.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(!own.name.is_empty() && own.ram > 0);
        assert!(processes.iter().all(|p| p.pid != 1));
    }
}
