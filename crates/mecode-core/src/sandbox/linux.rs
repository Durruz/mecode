use super::SandboxSpec;
use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

const PYTHON: &str = "/usr/bin/python3";

fn isolated(bytes: usize) -> Command {
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.current_dir("/").env_clear().args([
        "--unshare-user", "--unshare-pid", "--unshare-net", "--unshare-ipc", "--unshare-uts",
        "--die-with-parent", "--cap-drop", "ALL",
        "--ro-bind", PYTHON, PYTHON,
        "--dev", "/dev", "--tmpfs", "/tmp",
        "--setenv", "HOME", "/tmp", "--setenv", "LANG", "C.UTF-8",
    ]);
    // The dynamic loader, Python standard library and extension modules. No host
    // /proc, /etc, /run, home directories, session bus or application profile.
    for dir in ["/lib", "/lib64", "/usr/lib", "/usr/lib64"] {
        if Path::new(dir).is_dir() {
            cmd.args(["--ro-bind", dir, dir]);
        }
    }
    // SAFETY: only async-signal-safe syscalls between fork and exec. Limits are
    // inherited by the interpreter and cannot be raised above the hard limit.
    unsafe {
        cmd.pre_exec(move || {
            // Create the session before bwrap can fork. Cancellation during namespace
            // setup must reach the monitor as well as a partially started interpreter.
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            for (resource, limit) in [
                (libc::RLIMIT_AS, bytes as libc::rlim_t),
                (libc::RLIMIT_CORE, 0),
                (libc::RLIMIT_FSIZE, 8 * 1024 * 1024),
            ] {
                let limits = libc::rlimit { rlim_cur: limit, rlim_max: limit };
                if libc::setrlimit(resource, &limits) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    cmd
}

pub(super) fn probe() -> Result<()> {
    let status = isolated(512 * 1024 * 1024)
        .args(["--", PYTHON, "-I", "-B", "-S", "-c", "import ast,json,socket"])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().context("Установите bubblewrap и Python 3")?;
    ensure!(status.success(), "Не удалось запустить Python 3 в bubblewrap. Проверьте поддержку пространств имён пользователя.");
    Ok(())
}

pub(super) fn available() -> bool {
    probe().is_ok()
}

pub(super) struct Child {
    pub(super) id: u32,
    pub(super) stdin: Option<File>,
    pub(super) stdout: Option<File>,
    pub(super) stderr: Option<File>,
    process: Mutex<std::process::Child>,
}

impl Child {
    pub(super) fn has_exited(&self) -> bool {
        self.exit_code().is_some()
    }

    pub(super) fn exit_code(&self) -> Option<u32> {
        let status = self.process.lock().ok()?.try_wait().ok()??;
        Some(status.code().unwrap_or(-1) as u32)
    }

    pub(super) fn kill(&mut self) {
        let process = self.process.get_mut().unwrap_or_else(|e| e.into_inner());
        if !matches!(process.try_wait(), Ok(Some(_))) {
            // SAFETY: setsid made our unreaped child the leader of its own group.
            // Killing namespace PID 1 also stops any descendants that left the group.
            unsafe { libc::killpg(process.id() as libc::pid_t, libc::SIGKILL); }
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.kill();
    }
}

#[test]
#[ignore = "requires bubblewrap and unprivileged user namespaces"]
fn linux_isolation() {
    probe().unwrap();
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("sample"), b"ok").unwrap();
    let output = isolated(256 << 20)
        .arg("--ro-bind").arg(&dir).arg("/project")
        .args(["--", PYTHON, "-I", "-B", "-S", "-c", r#"
import os, socket
assert open('/project/sample').read() == 'ok'
assert not os.path.exists('/home') and not os.path.exists('/proc/self')
assert not os.path.exists('/etc/passwd')
assert not socket.if_nameindex() or socket.if_nameindex() == [(1, 'lo')]
try:
    open('/project/sample', 'w')
except OSError:
    pass
else:
    raise AssertionError('writable project')
"#]).output().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

pub(super) fn spawn(spec: &SandboxSpec) -> Result<Child> {
    let workspace = spec.workspace.canonicalize()?;
    ensure!(workspace.is_dir() && workspace.parent().is_some(), "Выберите папку проекта для Code Mode");
    ensure!(spec.interpreter == Path::new(PYTHON), "Для изоляции нужен системный Python 3");
    let mut process = isolated(spec.memory_limit_bytes)
        .arg("--ro-bind").arg(workspace).arg("/project")
        .arg("--ro-bind").arg(spec.harness.canonicalize()?).arg("/harness.py")
        .args(["--chdir", "/project", "--", PYTHON, "-I", "-B", "-S", "-X", "utf8", "/harness.py"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn()?;
    Ok(Child {
        id: process.id(),
        stdin: process.stdin.take().map(|s| File::from(OwnedFd::from(s))),
        stdout: process.stdout.take().map(|s| File::from(OwnedFd::from(s))),
        stderr: process.stderr.take().map(|s| File::from(OwnedFd::from(s))),
        process: Mutex::new(process),
    })
}
