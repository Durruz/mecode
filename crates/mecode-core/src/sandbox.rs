//! Изоляция процессов Code Mode на уровне ОС.
//!
//! Windows: процесс запускается в AppContainer без возможностей (нет сети, нет доступа к
//! профилю пользователя и чужим файлам) и в Job Object с уничтожением при закрытии и
//! лимитом памяти. Read-доступ контейнеру выдаётся только на папку проекта, каталог вызова
//! и каталог интерпретатора — через ACL для SID контейнера.
//!
//! Linux: bubblewrap изолирует файловую систему, сеть и процессы.
//! При отказе ядра создать пространства имён программа не запускается без согласия.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows_impl as platform;

use std::path::PathBuf;

/// Описание запуска в песочнице.
#[derive(Clone, Debug)]
pub struct SandboxSpec {
    /// Рабочая папка проекта: контейнер получает на неё чтение.
    pub workspace: PathBuf,
    /// Абсолютный путь к интерпретатору Python.
    pub interpreter: PathBuf,
    /// Файл обёртки, который читает интерпретатор.
    pub harness: PathBuf,
    /// Каталог вызова: сюда пишется обёртка, он же становится TEMP контейнера.
    pub scratch: PathBuf,
    /// Предел памяти процесса.
    pub memory_limit_bytes: usize,
}

/// Дочерний процесс в песочнице.
pub struct SandboxChild {
    #[cfg(any(windows, target_os = "linux"))]
    inner: platform::Child,
    #[cfg(not(any(windows, target_os = "linux")))]
    _private: (),
}

impl SandboxChild {
    /// Идентификатор процесса для журнала и диагностики.
    pub fn id(&self) -> u32 {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.id
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            0
        }
    }

    /// Поток stdin: задание пишется и закрывается, после чего интерпретатор читает EOF.
    pub fn stdin(&mut self) -> Option<tokio::fs::File> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.stdin.take().map(tokio::fs::File::from_std)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }

    pub fn stdout(&mut self) -> Option<tokio::fs::File> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.stdout.take().map(tokio::fs::File::from_std)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }

    pub fn stderr(&mut self) -> Option<tokio::fs::File> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.stderr.take().map(tokio::fs::File::from_std)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }

    /// Процесс уже завершился (проверка без ожидания).
    pub fn has_exited(&self) -> bool {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.has_exited()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            true
        }
    }

    /// Код завершения, если процесс уже вышел.
    pub fn exit_code(&self) -> Option<u32> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.exit_code()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }

    /// Уничтожает всё дерево процессов вызова: TerminateJobObject закрывает и потомков.
    pub fn kill(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.kill();
        }
    }
}

/// Проверка изоляции с причиной отказа: её показывает интерфейс и журнал.
pub fn availability() -> anyhow::Result<()> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        platform::probe()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        anyhow::bail!("изоляция Code Mode на этой платформе не реализована")
    }
}

/// Есть ли надёжная изоляция на уровне ОС.
pub fn available() -> bool {
    #[cfg(any(windows, target_os = "linux"))]
    {
        platform::available()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

/// Имя контейнера. Профиль создаётся один раз и переиспользуется между запусками.
pub const CONTAINER_NAME: &str = "MecodeCodeSandbox";

/// SID контейнера в строковом виде: по нему видно выданные папкам ACE.
pub fn container_sid() -> Option<String> {
    #[cfg(windows)]
    {
        windows_impl::container().ok().map(|container| container.sid_string.clone())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Запускает интерпретатор с обёрткой в изолированном процессе.
pub fn spawn(spec: &SandboxSpec) -> anyhow::Result<SandboxChild> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        Ok(SandboxChild { inner: platform::spawn(spec)? })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = spec;
        anyhow::bail!("изоляция Code Mode на этой платформе не реализована")
    }
}

/// Разрешает путь к настоящему интерпретатору: у venv-обёртки рядом лежит `pyvenv.cfg`
/// с `home = <каталог базовой установки>`. В песочнице нужен базовый Python, иначе
/// контейнеру пришлось бы открывать весь каталог venv.
pub fn resolve_interpreter(path: &std::path::Path) -> PathBuf {
    let Some(dir) = path.parent() else {
        return path.to_path_buf();
    };
    // У venv на Windows `python.exe` лежит в `Scripts`, а `pyvenv.cfg` — в корне venv.
    let candidates = [dir.join("pyvenv.cfg"), dir.parent().map(|up| up.join("pyvenv.cfg")).unwrap_or_default()];
    for cfg in candidates {
        let Ok(text) = std::fs::read_to_string(&cfg) else { continue };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            if !key.trim().eq_ignore_ascii_case("home") {
                continue;
            }
            let base = std::path::Path::new(value.trim()).join(if cfg!(windows) { "python.exe" } else { "python3" });
            if base.is_file() {
                return base;
            }
        }
    }
    path.to_path_buf()
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
        EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows_sys::Win32::Foundation::SetHandleInformation;

    use super::SandboxSpec;

    const PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES: usize = 0x0002_0009;
    const HANDLE_FLAG_INHERIT: u32 = 1;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    const POLL_MS: u32 = 20;

    /// Профиль контейнера: SID создаётся один раз за процесс приложения.
    pub(super) struct Container {
        sid: PSID,
        pub(super) sid_string: String,
    }

    // SID — обычный указатель на память, выделенную LocalAlloc; он живёт до конца процесса
    // приложения и не изменяется, поэтому им можно пользоваться из разных потоков.
    unsafe impl Send for Container {}
    unsafe impl Sync for Container {}

    pub(super) fn container() -> anyhow::Result<&'static Container> {
        static CELL: OnceLock<Result<Container, String>> = OnceLock::new();
        let value = CELL.get_or_init(|| create_container().map_err(|e| format!("{e:#}")));
        match value {
            Ok(container) => Ok(container),
            Err(message) => anyhow::bail!("{message}"),
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_container() -> anyhow::Result<Container> {
        let name = wide(super::CONTAINER_NAME);
        let mut sid: PSID = std::ptr::null_mut();
        // Профиль создаётся при первом запуске; повторный вызов возвращает ERROR_ALREADY_EXISTS.
        let hr = unsafe { CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), std::ptr::null(), 0, &mut sid) };
        if hr != 0 {
            let code = win32_from_hresult(hr);
            if code != ERROR_ALREADY_EXISTS {
                anyhow::bail!("CreateAppContainerProfile: 0x{hr:08x}");
            }
            let mut derived: PSID = std::ptr::null_mut();
            let hr = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut derived) };
            anyhow::ensure!(hr == 0, "DeriveAppContainerSidFromAppContainerName: 0x{hr:08x}");
            sid = derived;
        }
        anyhow::ensure!(!sid.is_null(), "контейнер без SID");

        let mut raw: *mut u16 = std::ptr::null_mut();
        let ok = unsafe { ConvertSidToStringSidW(sid, &mut raw) };
        anyhow::ensure!(ok != 0, "ConvertSidToStringSidW: {}", unsafe { GetLastError() });
        let sid_string = read_wide(raw);
        unsafe { LocalFree(raw as *mut c_void as *mut _) };
        Ok(Container { sid, sid_string })
    }

    fn win32_from_hresult(hr: i32) -> i32 {
        // HRESULT_FROM_WIN32: старшие 16 бит 0x8007, младшие — код Win32.
        let code = (hr as u32 & 0xFFFF) as i32;
        if code == 0 { hr } else { code }
    }

    fn read_wide(raw: *const u16) -> String {
        if raw.is_null() {
            return String::new();
        }
        let mut len = 0;
        unsafe {
            while *raw.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(raw, len))
        }
    }

    /// Список папок, на которые контейнеру уже выдан доступ, с числом активных вызовов.
    /// Доступ снимается, когда завершается последний вызов этой папки: ACE не остаётся
    /// в списке доступа после работы Code Mode.
    fn registry() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, (usize, &'static str)>> {
        static ACTIVE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, (usize, &'static str)>>> =
            std::sync::OnceLock::new();
        ACTIVE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
    }

    /// Выданные права на время вызова. Снимает ACE, когда уничтожается последний держатель.
    pub(super) struct AclGuard {
        held: Vec<PathBuf>,
    }

    impl AclGuard {
        fn new() -> Self {
            Self { held: Vec::new() }
        }

        fn add(&mut self, path: &Path, rights: &'static str) -> anyhow::Result<()> {
            let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            acquire(&path, rights)?;
            self.held.push(path);
            Ok(())
        }

        fn release(&mut self) {
            for path in self.held.drain(..) {
                release(&path);
            }
        }
    }

    impl Drop for AclGuard {
        fn drop(&mut self) {
            self.release();
        }
    }

    fn acquire(path: &Path, rights: &'static str) -> anyhow::Result<()> {
        let sid = &container()?.sid_string;
        let mut active = registry().lock().unwrap();
        match active.get_mut(path) {
            Some((count, granted)) => {
                if *granted != rights {
                    grant(path, sid, rights)?;
                    *granted = rights;
                }
                *count += 1;
            }
            None => {
                // Прошлые сборки оставляли ACE навсегда: снимаем остаток перед выдачей.
                let _ = icacls(path, "/remove:g", &format!("*{sid}"));
                grant(path, sid, rights)?;
                active.insert(path.to_path_buf(), (1, rights));
            }
        }
        Ok(())
    }

    fn release(path: &Path) {
        let Some(sid) = container().ok().map(|container| container.sid_string.clone()) else {
            return;
        };
        let mut active = registry().lock().unwrap();
        let Some((count, _)) = active.get_mut(path) else { return };
        *count = count.saturating_sub(1);
        if *count > 0 {
            return;
        }
        if let Err(e) = icacls(path, "/remove:g", &format!("*{sid}")) {
            tracing::warn!("не удалось снять доступ контейнера к {}: {e:#}", path.display());
        }
        active.remove(path);
    }

    fn grant(path: &Path, sid: &str, rights: &str) -> anyhow::Result<()> {
        icacls(path, "/grant", &format!("*{sid}{rights}"))
    }

    /// Вызов `icacls` для одной папки. Ошибка содержит вывод утилиты.
    fn icacls(path: &Path, flag: &str, argument: &str) -> anyhow::Result<()> {
        let output = crate::process::quiet(&mut std::process::Command::new("icacls"))
            .arg(path)
            .arg(flag)
            .arg(argument)
            .arg("/Q")
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "icacls {flag} {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    }

    fn wide_env(vars: &[(&str, String)]) -> Vec<u16> {
        let mut sorted = vars.to_vec();
        sorted.sort_by_key(|a| a.0.to_uppercase());
        let mut block: Vec<u16> = Vec::new();
        for (key, value) in sorted {
            block.extend(format!("{key}={value}").encode_utf16());
            block.push(0);
        }
        block.push(0);
        block
    }

    pub(super) struct Child {
        pub(super) id: u32,
        pub(super) stdin: Option<File>,
        pub(super) stdout: Option<File>,
        pub(super) stderr: Option<File>,
        process: HANDLE,
        job: HANDLE,
        acl: AclGuard,
    }

    unsafe impl Send for Child {}

    impl Drop for Child {
        fn drop(&mut self) {
            self.kill();
            // Процесс уже завершён: доступ контейнера к папкам больше не нужен.
            self.acl.release();
            unsafe {
                if !self.process.is_null() {
                    CloseHandle(self.process);
                    self.process = std::ptr::null_mut();
                }
                if !self.job.is_null() {
                    CloseHandle(self.job);
                    self.job = std::ptr::null_mut();
                }
            }
        }
    }

    impl Child {
        pub(super) fn has_exited(&self) -> bool {
            matches!(unsafe { WaitForSingleObject(self.process, 0) }, WAIT_OBJECT_0)
        }

        pub(super) fn exit_code(&self) -> Option<u32> {
            if !self.has_exited() {
                return None;
            }
            let mut code = 0u32;
            let ok = unsafe { GetExitCodeProcess(self.process, &mut code) };
            (ok != 0).then_some(code)
        }

        pub(super) fn kill(&mut self) {
            if self.process.is_null() || self.has_exited() {
                return;
            }
            // Job Object убивает и потомков; TerminateProcess — страховка для самого процесса.
            if !self.job.is_null() {
                unsafe { TerminateJobObject(self.job, 1) };
            }
            unsafe {
                TerminateProcess(self.process, 1);
                WaitForSingleObject(self.process, POLL_MS * 50);
            }
        }
    }

    fn inherit(sa: &SECURITY_ATTRIBUTES) -> SECURITY_ATTRIBUTES {
        *sa
    }

    pub(super) fn probe() -> anyhow::Result<()> {
        container().map(|_| ())
    }

    pub(super) fn available() -> bool {
        container().is_ok()
    }

    pub(super) fn spawn(spec: &SandboxSpec) -> anyhow::Result<Child> {
        let container = container()?;
        // Доступ выдаётся на время вызова и снимается вместе с процессом.
        let mut acl = AclGuard::new();
        acl.add(&spec.workspace, ":(OI)(CI)(RX)")?;
        acl.add(&spec.scratch, ":(OI)(CI)(M)")?;
        if let Some(dir) = spec.interpreter.parent() {
            acl.add(dir, ":(OI)(CI)(RX)")?;
        }

        // Job Object: уничтожение при закрытии ручки и предел памяти на процесс.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        anyhow::ensure!(!job.is_null(), "CreateJobObjectW: {}", unsafe { GetLastError() });
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = spec.memory_limit_bytes;
        let ok = unsafe {
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const c_void, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32)
        };
        anyhow::ensure!(ok != 0, "SetInformationJobObject: {}", unsafe { GetLastError() });

        // Трубы с наследованием только детских концов: иначе stdin не закроется.
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
        let mut stdin_read: HANDLE = std::ptr::null_mut();
        let mut stdin_write: HANDLE = std::ptr::null_mut();
        let mut stdout_read: HANDLE = std::ptr::null_mut();
        let mut stdout_write: HANDLE = std::ptr::null_mut();
        let mut stderr_read: HANDLE = std::ptr::null_mut();
        let mut stderr_write: HANDLE = std::ptr::null_mut();
        for (read, write) in [(&mut stdin_read, &mut stdin_write), (&mut stdout_read, &mut stdout_write), (&mut stderr_read, &mut stderr_write)] {
            anyhow::ensure!(
                unsafe { CreatePipe(read, write, &inherit(&sa), 0) } != 0,
                "CreatePipe: {}",
                unsafe { GetLastError() }
            );
        }
        for handle in [stdin_write, stdout_read, stderr_read] {
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
        }

        // Атрибут процесса: контейнер без возможностей — без сети и без доступа к профилю.
        let mut size = 0usize;
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut attributes = vec![0u8; size.max(1)];
        anyhow::ensure!(
            unsafe {
                InitializeProcThreadAttributeList(
                    attributes.as_mut_ptr() as *mut _,
                    1,
                    0,
                    &mut size,
                )
            } != 0,
            "InitializeProcThreadAttributeList: {}",
            unsafe { GetLastError() }
        );
        let mut capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.sid, Capabilities: std::ptr::null_mut(), CapabilityCount: 0, Reserved: 0 };
        anyhow::ensure!(
            unsafe {
                UpdateProcThreadAttribute(
                    attributes.as_mut_ptr() as *mut _,
                    0,
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                    &mut capabilities as *mut _ as *const c_void,
                    std::mem::size_of::<SECURITY_CAPABILITIES>(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } != 0,
            "UpdateProcThreadAttribute: {}",
            unsafe { GetLastError() }
        );

        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = stdin_read;
        startup.StartupInfo.hStdOutput = stdout_write;
        startup.StartupInfo.hStdError = stderr_write;
        startup.lpAttributeList = attributes.as_mut_ptr() as *mut c_void;

        // AppContainer не запускается с урезанным окружением: нужны профильные пути.
        let scratch = spec.scratch.to_string_lossy().to_string();
        let env = wide_env(&[
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            ("SystemRoot", std::env::var("SystemRoot").unwrap_or_default()),
            ("LOCALAPPDATA", std::env::var("LOCALAPPDATA").unwrap_or_default()),
            ("USERPROFILE", std::env::var("USERPROFILE").unwrap_or_default()),
            ("TEMP", scratch.clone()),
            ("TMP", scratch),
            ("PYTHONIOENCODING", "utf-8".into()),
        ]);
        let command = format!("\"{}\" \"{}\"", spec.interpreter.display(), spec.harness.display());
        let mut command_wide = wide(&command);
        let cwd_wide = wide(&spec.workspace.to_string_lossy());
        let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let started = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command_wide.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                env.as_ptr() as *const c_void,
                cwd_wide.as_ptr(),
                &mut startup as *mut STARTUPINFOEXW as *const _,
                &mut process,
            )
        };
        unsafe { DeleteProcThreadAttributeList(attributes.as_mut_ptr() as *mut _) };
        for handle in [stdin_read, stdout_write, stderr_write] {
            unsafe { CloseHandle(handle) };
        }
        anyhow::ensure!(started != 0, "CreateProcessW: {}", unsafe { GetLastError() });

        let assigned = unsafe { AssignProcessToJobObject(job, process.hProcess) };
        if assigned == 0 {
            let code = unsafe { GetLastError() };
            unsafe {
                TerminateProcess(process.hProcess, 1);
                CloseHandle(process.hThread);
                CloseHandle(process.hProcess);
                CloseHandle(job);
                CloseHandle(stdin_write);
                CloseHandle(stdout_read);
                CloseHandle(stderr_read);
            }
            anyhow::bail!("AssignProcessToJobObject: {code}");
        }
        unsafe {
            ResumeThread(process.hThread);
            CloseHandle(process.hThread);
        }
        Ok(Child {
            id: process.dwProcessId,
            stdin: Some(unsafe { File::from_raw_handle(stdin_write as RawHandle) }),
            stdout: Some(unsafe { File::from_raw_handle(stdout_read as RawHandle) }),
            stderr: Some(unsafe { File::from_raw_handle(stderr_read as RawHandle) }),
            process: process.hProcess,
            job,
            acl,
        })
    }
}
