//! Machine-wide samples, requested only while the resource panel is visible.
use serde::Serialize;

#[derive(Default, Serialize)]
pub struct Snapshot {
    cpu: Option<u64>,
    ram: Option<(u64, u64)>,
    gpus: Vec<Gpu>,
}

#[derive(Serialize)]
struct Gpu {
    name: String,
    load: Option<u64>,
    memory: Option<(u64, u64)>,
}

#[cfg(any(windows, target_os = "linux", test))]
fn cpu_load(before: (u64, u64), after: (u64, u64)) -> Option<u64> {
    let elapsed = after.1.checked_sub(before.1)?;
    let idle = after.0.checked_sub(before.0)?;
    (elapsed > 0 && idle <= elapsed).then(|| (elapsed - idle).saturating_mul(100) / elapsed)
}

#[cfg(any(windows, target_os = "linux", test))]
fn parse_gpu(line: &str) -> Option<Gpu> {
    let mut fields = line.rsplitn(4, ',').map(str::trim);
    let total = fields.next()?.parse::<u64>().ok();
    let used = fields.next()?.parse::<u64>().ok();
    let load = fields.next()?.parse::<u64>().ok().filter(|n| *n <= 100);
    let name = fields.next()?.trim_matches('"');
    if name.is_empty() {
        return None;
    }
    Some(Gpu {
        name: name.into(),
        load,
        memory: used
            .zip(total)
            .filter(|(used, total)| *total > 0 && used <= total),
    })
}

#[cfg(any(windows, target_os = "linux"))]
mod platform {
    use super::*;
    use std::time::Duration;
    #[cfg(windows)]
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    #[cfg(windows)]
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            SystemInformation::{GetSystemDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    };

    #[cfg(target_os = "linux")]
    fn times() -> Option<(u64, u64)> {
        linux_times(&std::fs::read_to_string("/proc/stat").ok()?)
    }

    #[cfg(target_os = "linux")]
    fn ram() -> Option<(u64, u64)> {
        linux_ram(&std::fs::read_to_string("/proc/meminfo").ok()?)
    }

    #[cfg(windows)]
    fn times() -> Option<(u64, u64)> {
        let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: all three pointers reference distinct writable FILETIME values.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        Some((ticks(idle), ticks(kernel).checked_add(ticks(user))?))
    }

    #[cfg(windows)]
    fn ram() -> Option<(u64, u64)> {
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: dwLength describes the full writable structure.
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 || m.ullTotalPhys == 0 {
            return None;
        }
        Some((
            (m.ullTotalPhys.checked_sub(m.ullAvailPhys)?) >> 20,
            m.ullTotalPhys >> 20,
        ))
    }

    #[cfg(windows)]
    fn nvidia_command() -> Option<tokio::process::Command> {
        // Never resolve executables in the project directory or via PATH.
        let mut dir = [0u16; 512];
        // SAFETY: the length is in UTF-16 code units, including space for the terminator.
        let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
        if n == 0 || n >= dir.len() {
            return None;
        }
        let system = PathBuf::from(OsString::from_wide(&dir[..n]));
        let mut cmd = tokio::process::Command::new(system.join("nvidia-smi.exe"));
        cmd.current_dir(system).creation_flags(0x0800_0000);
        Some(cmd)
    }

    async fn nvidia() -> Option<Vec<Gpu>> {
        #[cfg(windows)]
        let mut cmd = nvidia_command()?;
        #[cfg(target_os = "linux")]
        let mut cmd = tokio::process::Command::new("/usr/bin/nvidia-smi");
        let output = cmd
            .kill_on_drop(true)
            .args([
                "--query-gpu=name,utilization.gpu,memory.used,memory.total",
                "--format=csv,noheader,nounits",
            ])
            .output();
        let data = tokio::time::timeout(Duration::from_secs(3), output)
            .await
            .ok()?
            .ok()?;
        if !data.status.success() {
            return None;
        }
        Some(
            String::from_utf8_lossy(&data.stdout)
                .lines()
                .filter_map(parse_gpu)
                .collect(),
        )
    }

    pub async fn read() -> Snapshot {
        let cpu = async {
            let start = times()?;
            tokio::time::sleep(Duration::from_millis(250)).await;
            cpu_load(start, times()?)
        };
        let (cpu, gpus) = tokio::join!(cpu, nvidia());
        Snapshot {
            cpu,
            ram: ram(),
            gpus: gpus.unwrap_or_default(),
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn linux_times(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" { return None; }
    // guest and guest_nice are already counted in user and nice.
    let mut ticks = [0u64; 8];
    for tick in &mut ticks {
        *tick = fields.next()?.parse().ok()?;
    }
    Some((ticks[3].checked_add(ticks[4])?, ticks.into_iter().try_fold(0u64, u64::checked_add)?))
}

#[cfg(any(target_os = "linux", test))]
fn linux_ram(info: &str) -> Option<(u64, u64)> {
    let kib = |key: &str| info.lines().find_map(|line| line.strip_prefix(key))?
        .split_whitespace().next()?.parse::<u64>().ok();
    let total = kib("MemTotal:")?;
    let used = total.checked_sub(kib("MemAvailable:")?)?;
    (total >= 1024).then_some((used / 1024, total / 1024))
}

#[tauri::command]
pub async fn resource_snapshot() -> Snapshot {
    #[cfg(any(windows, target_os = "linux"))]
    {
        platform::read().await
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Snapshot::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_proc_samples_exclude_guest_and_use_available_memory() {
        assert_eq!(linux_times("cpu  1 2 3 4 5 6 7 8 9 10\ncpu0 2"), Some((9, 36)));
        assert_eq!(linux_times("cpu  1 2"), None);
        assert_eq!(linux_ram("MemTotal: 4096 kB\nMemFree: 1 kB\nMemAvailable: 1024 kB"), Some((3, 4)));
        assert_eq!(linux_ram("MemTotal: 4096 kB"), None);
    }
    #[test]
    fn cpu_uses_kernel_including_idle_and_user() {
        assert_eq!(cpu_load((12, 100), (42, 200)), Some(70));
        assert_eq!(cpu_load((12, 100), (12, 100)), None);
        assert_eq!(cpu_load((12, 100), (100, 120)), None);
    }
    #[test]
    fn missing_metrics_are_not_zeroes() {
        let g = parse_gpu("NVIDIA RTX, 0, 2048, 16303").unwrap();
        assert_eq!((g.load, g.memory), (Some(0), Some((2048, 16303))));
        let g = parse_gpu("GPU, N/A, 120, 50").unwrap();
        assert_eq!((g.load, g.memory), (None, None));
        assert!(parse_gpu("error").is_none());
    }
}
