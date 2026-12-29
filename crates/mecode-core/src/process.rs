//! Запуск команд оболочки и завершение всего дерева процессов.
//!
//! `Child::kill` завершает только сам процесс. Оболочки, серверы и сборки, которые он запустил,
//! продолжают работать, поэтому на Windows потомки собираются в Job Object, на Linux — в группу.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command};

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};

/// Процесс и всё, что он запустил. Если дерево просто отбросить, оно завершится;
/// `release` оставляет потомков работать.
pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<OwnedHandle>,
    #[cfg(target_os = "linux")]
    group: libc::pid_t,
    #[cfg(target_os = "linux")]
    held: AtomicBool,
}

impl ProcessTree {
    #[cfg(target_os = "linux")]
    fn group(pid: u32) -> Self {
        Self { group: pid as libc::pid_t, held: AtomicBool::new(true) }
    }

    /// Запускает процесс без окна консоли сразу внутри дерева.
    ///
    /// На Windows он создаётся приостановленным и начинает работать, только попав в задание.
    /// Иначе быстрая оболочка успевает породить потомка, который заданию не принадлежит
    /// и переживает «Стоп».
    pub fn spawn(cmd: &mut Command) -> std::io::Result<(Child, Self)> {
        #[cfg(windows)]
        {
            std::os::windows::process::CommandExt::creation_flags(cmd, SUSPENDED);
            let mut child = cmd.spawn()?;
            match Self::adopt(child.as_raw_handle(), child.id()) {
                Ok(tree) => Ok((child, tree)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(error)
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // setpgid выполняется до exec, пока оболочка ещё не породила потомков.
            let child = cmd.process_group(0).spawn()?;
            let tree = Self::group(child.id());
            Ok((child, tree))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Ok((cmd.spawn()?, Self {}))
    }

    pub fn spawn_async(cmd: &mut tokio::process::Command) -> std::io::Result<(tokio::process::Child, Self)> {
        #[cfg(windows)]
        {
            let mut child = cmd.creation_flags(SUSPENDED).spawn()?;
            let started = match (child.raw_handle(), child.id()) {
                (Some(process), Some(id)) => Self::adopt(process, id),
                _ => Err(std::io::Error::other("процесс завершился при запуске")),
            };
            match started {
                Ok(tree) => Ok((child, tree)),
                Err(error) => {
                    let _ = child.start_kill();
                    Err(error)
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            let child = cmd.process_group(0).spawn()?;
            let id = child.id().ok_or_else(|| std::io::Error::other("процесс завершился при запуске"))?;
            Ok((child, Self::group(id)))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Ok((cmd.spawn()?, Self {}))
    }

    /// Берёт приостановленный процесс в задание и отпускает его.
    #[cfg(windows)]
    fn adopt(process: RawHandle, id: u32) -> std::io::Result<Self> {
        // В тестах опоздание постоянное, чтобы гонка проявлялась всегда, а не иногда.
        #[cfg(test)]
        std::thread::sleep(std::time::Duration::from_millis(40));
        let tree = Self::attach(process);
        resume(id)?;
        Ok(tree)
    }

    /// Завершает процесс и всех его потомков.
    pub fn kill(&self) {
        #[cfg(target_os = "linux")]
        {
            self.held.store(false, Ordering::Relaxed);
            // SAFETY: положительный PGID выдан ядром отдельной группе запущенной команды.
            if self.group > 1 && unsafe { libc::killpg(self.group, libc::SIGKILL) } != 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    tracing::warn!("не удалось завершить группу процессов: {error}");
                }
            }
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            use windows_sys::Win32::System::JobObjects::TerminateJobObject;
            // SAFETY: дескриптор задания принадлежит `self` и открыт.
            if unsafe { TerminateJobObject(job.as_raw_handle(), 1) } == 0 {
                tracing::warn!("не удалось завершить дерево процессов: {}", std::io::Error::last_os_error());
            }
        }
    }

    /// Потомки переживут закрытие дерева: агент завершил ход и оставил их в фоне намеренно.
    pub fn release(&self) {
        self.kill_on_close(false);
    }

    /// Остались ли процессы, отвязанные от `root`: например, сервер, запущенный командой, которая уже закончилась.
    /// Такие процессы нельзя завершать вместе со следующим ходом.
    pub fn has_detached(&self, root: u32) -> bool {
        #[cfg(windows)]
        {
            let Some(job) = &self.job else { return false };
            let members = members(job);
            let parents = parents();
            members.iter().any(|&id| {
                let mut at = id;
                // Число шагов ограничено: номера процессов в Windows используются повторно.
                for _ in 0..64 {
                    if at == root { return false; }
                    match parents.get(&at) {
                        Some(parent) if members.contains(parent) => at = *parent,
                        _ => return true,
                    }
                }
                true
            })
        }
        #[cfg(target_os = "linux")]
        {
            // Если родитель уже вышел, его потомок в нашей группе усыновлён
            // init или subreaper вне группы. Не брать такой сервер в новый ход.
            let Ok(entries) = std::fs::read_dir("/proc") else { return true };
            let mut members = std::collections::HashMap::new();
            for entry in entries.flatten() {
                let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
                let Ok(stat) = std::fs::read(entry.path().join("stat")) else { continue };
                // Имя процесса в скобках может содержать пробелы, ')' и не-UTF-8.
                let Some(tail) = stat.rsplit(|&b| b == b')').next() else { continue };
                let Ok(fields) = std::str::from_utf8(tail) else { continue };
                let mut fields = fields.split_ascii_whitespace();
                let state = fields.next();
                let parent = fields.next().and_then(|v| v.parse::<u32>().ok());
                let group = fields.next().and_then(|v| v.parse::<i32>().ok());
                if group == Some(self.group) && state != Some("Z") && let Some(parent) = parent {
                    members.insert(pid, parent);
                }
            }
            members.iter().any(|(&pid, parent)| pid != root && !members.contains_key(parent))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = root;
            false
        }
    }

    /// Снова завершать потомков вместе с деревом: процесс взят в новый ход.
    pub fn hold(&self) {
        self.kill_on_close(true);
    }

    fn kill_on_close(&self, enabled: bool) {
        #[cfg(windows)]
        if let Some(job) = &self.job
            && let Err(error) = limit(job, enabled)
        {
            tracing::warn!("не удалось изменить режим дерева процессов: {error}");
        }
        #[cfg(target_os = "linux")]
        self.held.store(enabled, Ordering::Relaxed);
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = enabled;
    }

    // Потомки наследуют членство в задании.
    #[cfg(windows)]
    fn attach(process: RawHandle) -> Self {
        let job = (|| {
            use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
            // SAFETY: безымянное задание получает единственного владельца. Дескриптор процесса
            // одолжен у живого `Child`.
            unsafe {
                let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if raw.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let job = OwnedHandle::from_raw_handle(raw);
                limit(&job, true)?;
                if AssignProcessToJobObject(raw, process) == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(job)
            }
        })();
        match job {
            Ok(job) => Self { job: Some(job) },
            Err(error) => {
                tracing::warn!("дерево процессов не отслеживается: {error}");
                Self { job: None }
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        if *self.held.get_mut() {
            self.kill();
        }
    }
}

#[cfg(windows)]
const SUSPENDED: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW
    | windows_sys::Win32::System::Threading::CREATE_SUSPENDED;

/// Отпускает главный поток процесса, созданного приостановленным: другие потоки в нём ещё не появились.
#[cfg(windows)]
fn resume(process: u32) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    // SAFETY: каждый полученный дескриптор сразу получает единственного владельца,
    // `entry` живёт до конца обхода и знает свой размер.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snapshot.as_raw_handle(), &raw mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == process {
                let raw = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if raw.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let thread = OwnedHandle::from_raw_handle(raw);
                if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    return Err(std::io::Error::last_os_error());
                }
                return Ok(());
            }
            more = Thread32Next(snapshot.as_raw_handle(), &raw mut entry);
        }
    }
    Err(std::io::Error::other("у нового процесса не нашёлся поток"))
}

/// Живые процессы задания.
#[cfg(windows)]
fn members(job: &OwnedHandle) -> std::collections::HashSet<u32> {
    use windows_sys::Win32::System::JobObjects::{
        JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
    };
    const HEADER: usize = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
    let mut list = vec![0usize; HEADER + 1024];
    // SAFETY: буфер выровнен по указателю, его размер передан верно, дескриптор открыт.
    let done = unsafe {
        QueryInformationJobObject(job.as_raw_handle(), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(),
            size_of_val(list.as_slice()) as u32, std::ptr::null_mut())
    };
    if done == 0 { return Default::default(); }
    // SAFETY: заголовок заполнен системой и лежит в начале буфера.
    let count = unsafe { (*list.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()).NumberOfProcessIdsInList };
    list[HEADER..].iter().take(count as usize).map(|&id| id as u32).collect()
}

/// Процесс → его родитель.
#[cfg(windows)]
fn parents() -> std::collections::HashMap<u32, u32> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let mut parents = std::collections::HashMap::new();
    // SAFETY: снимок сразу получает владельца, `entry` живёт до конца обхода и знает свой размер.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE { return parents; }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &raw mut entry);
        while more != 0 {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(snapshot.as_raw_handle(), &raw mut entry);
        }
    }
    parents
}

#[cfg(windows)]
fn limit(job: &OwnedHandle, kill_on_close: bool) -> std::io::Result<()> {
    use windows_sys::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    if kill_on_close {
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    }
    // SAFETY: структура нужного размера живёт до конца вызова, дескриптор открыт.
    let done = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if done == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// Запуск консольной программы без окна. Mecode — оконное приложение, своей консоли у него нет,
/// поэтому для `git` или `python` Windows открыла бы на экране терминал.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    cmd
}

/// Строка команды в системной оболочке, без окна консоли.
pub fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("cmd");
        // `arg` превратил бы кавычки внутри команды в `\"`, а cmd такой записи не понимает.
        // С `/S` он снимает только внешнюю пару кавычек.
        cmd.raw_arg(format!("/D /S /C \"{command}\"")).creation_flags(0x0800_0000);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

/// Читает вывод по строкам до конца потока. Строка не в UTF-8 не обрывает чтение.
pub fn read_lines(reader: impl Read, mut line: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes).is_ok_and(|read| read > 0) {
        while matches!(bytes.last(), Some(b'\n' | b'\r')) {
            bytes.pop();
        }
        line(decode(&bytes));
        bytes.clear();
    }
}

/// UTF-8, а если строка не в нём, то кодовая страница консоли: cmd пишет на русской Windows в cp866.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        #[cfg(windows)]
        Err(_) => decode_page(bytes, windows_sys::Win32::Globalization::CP_OEMCP),
        #[cfg(not(windows))]
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(windows)]
fn decode_page(bytes: &[u8], page: u32) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    let Ok(length) = i32::try_from(bytes.len()) else {
        return String::from_utf8_lossy(bytes).into_owned();
    };
    // В однобайтовой и двухбайтовой кодировке символов не больше, чем байтов.
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: оба буфера живут до конца вызова, их длины переданы верно.
    let count = unsafe { MultiByteToWideChar(page, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), length) };
    match usize::try_from(count) {
        Ok(count) if count > 0 => String::from_utf16_lossy(&wide[..count]),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Процесс-«часы» для тестов: пишет в файл, пока жив.
#[cfg(test)]
pub(crate) mod ticker {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    const FILE: &str = "MECODE_TEST_TICKER";

    /// Команда запускает тестовый exe в режиме часов.
    pub(crate) fn command(file: &Path) -> std::process::Command {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "process::ticker::run", "--nocapture"])
            .env(FILE, file)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd
    }

    pub(crate) fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mecode-ticker-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn run() {
        let Some(file) = std::env::var_os(FILE) else { return };
        for tick in 0..400 {
            if tick > 0 && !std::path::Path::new(&file).exists() {
                return;
            }
            std::fs::write(&file, tick.to_string()).unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn value(file: &Path) -> String {
        std::fs::read_to_string(file).unwrap_or_default()
    }

    pub(crate) async fn started(file: &Path) {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while value(file).is_empty() {
            assert!(std::time::Instant::now() < deadline, "потомок не запустился");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Удаление файла останавливает часы.
    pub(crate) async fn stop(file: &Path) {
        while file.exists() {
            let _ = std::fs::remove_file(file);
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// Часы идут, если за секунду значение изменилось.
    pub(crate) async fn alive(file: &Path) -> bool {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let before = value(file);
        tokio::time::sleep(Duration::from_millis(800)).await;
        value(file) != before
    }

    /// Часы остановились. На загруженной машине завершённый процесс исчезает не сразу, а выживший тикает 20 секунд.
    pub(crate) async fn ended(file: &Path) -> bool {
        for _ in 0..8 {
            if !alive(file).await { return true; }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[cfg(windows)]
    fn shell_with_ticker(file: &std::path::Path) -> (Child, ProcessTree) {
        // cmd запускает часы через `start /b` и ждёт: часы — внук теста, как у настоящего агента.
        let exe = std::env::current_exe().unwrap();
        let mut cmd = shell_command(&format!(
            "start /b \"\" \"{}\" --exact process::ticker::run --nocapture >nul & ping -n 30 127.0.0.1 >nul",
            exe.display()
        ));
        cmd.env("MECODE_TEST_TICKER", file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        ProcessTree::spawn(&mut cmd).unwrap()
    }

    #[cfg(target_os = "linux")]
    fn shell_with_ticker(file: &std::path::Path) -> (Child, ProcessTree) {
        let mut cmd = shell_command(r#""$EXE" --exact process::ticker::run --nocapture & wait"#);
        cmd.env("EXE", std::env::current_exe().unwrap())
            .env("MECODE_TEST_TICKER", file)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        ProcessTree::spawn(&mut cmd).unwrap()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_async_stop_reaches_orphan_in_same_group() {
        let file = ticker::file("async");
        let mut cmd = tokio::process::Command::from(shell_command(
            r#"( "$EXE" --exact process::ticker::run --nocapture & ) ; sleep 30 & wait"#,
        ));
        cmd.env("EXE", std::env::current_exe().unwrap())
            .env("MECODE_TEST_TICKER", &file)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let (mut child, tree) = ProcessTree::spawn_async(&mut cmd).unwrap();
        ticker::started(&file).await;
        assert!(tree.has_detached(child.id().unwrap()));
        tree.kill();
        child.wait().await.unwrap();
        assert!(ticker::ended(&file).await);
        ticker::stop(&file).await;
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[tokio::test]
    async fn tree_ends_with_its_owner_unless_released() {
        for (name, act, survives) in [
            ("kill", (|tree| tree.kill()) as fn(&ProcessTree), false),
            ("drop", |_| {}, false),
            ("release", |tree| tree.release(), true),
            ("hold", |tree| { tree.release(); tree.hold() }, false),
        ] {
            let file = ticker::file(name);
            let (mut child, tree) = shell_with_ticker(&file);
            ticker::started(&file).await;
            act(&tree);
            drop(tree);
            let alive = if survives { ticker::alive(&file).await } else { !ticker::ended(&file).await };
            #[cfg(windows)]
            if survives {
                // Убираем за собой: сам тест не должен оставлять процессы.
                let _ = Command::new("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"])
                    .stdout(Stdio::null()).stderr(Stdio::null()).status();
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&file);
            assert_eq!(alive, survives, "{name}");
        }
    }

    #[test]
    fn shell_keeps_quotes_and_reads_past_foreign_bytes() {
        let dir = std::env::temp_dir().join(format!("mecode shell {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // «Привет» в cp866: недопустимый UTF-8.
        std::fs::write(dir.join("bytes.txt"), b"\x8f\xe0\xa8\xa2\xa5\xe2\r\n").unwrap();
        let (script, print, text) = if cfg!(windows) {
            ("my tool.cmd", "type", "@echo off\r\necho [%~1]\r\n")
        } else {
            ("my tool.sh", "cat", "echo \"[$1]\"\n")
        };
        std::fs::write(dir.join(script), text).unwrap();
        let launcher = if cfg!(windows) { "" } else { "sh " };
        let command = format!("{launcher}\"{}\" \"a b\" && {print} bytes.txt && echo \"after\"", dir.join(script).display());
        let output = shell_command(&command).current_dir(&dir).output().unwrap();
        let mut lines = Vec::new();
        read_lines(&output.stdout[..], |line| lines.push(line));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(lines.len(), 3, "{lines:?} {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(lines[0], "[a b]");
        assert!(!lines[1].is_empty());
        assert!(lines[2].contains("after"));
    }

    #[cfg(windows)]
    #[test]
    fn console_code_page_is_decoded() {
        assert_eq!(decode_page(b"\x8f\xe0\xa8\xa2\xa5\xe2", 866), "Привет");
        assert_eq!(decode("Привет".as_bytes()), "Привет");
    }
}
