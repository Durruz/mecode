"""Mecode Windows port: native Git Bash, file locks and process-tree lifetime."""
from __future__ import annotations

import contextlib
import ctypes
import msvcrt
import os
import shutil
import subprocess
from ctypes import wintypes
from pathlib import Path


def bash() -> str:
    # Windows' System32/bash.exe is a WSL launcher, not a local shell.
    candidates = []
    git = shutil.which('git.exe')
    if git:
        candidates.append(Path(git).parent.parent / 'bin/bash.exe')
    for key in ('ProgramW6432', 'ProgramFiles', 'LOCALAPPDATA'):
        if os.environ.get(key):
            root = Path(os.environ[key])
            candidates += [root / 'Git/bin/bash.exe', root / 'Programs/Git/bin/bash.exe']
    for path in candidates:
        if path.is_file():
            return str(path)
    raise FileNotFoundError('FreeHand: установите Git for Windows с Git Bash и перезапустите Mecode.')


@contextlib.contextmanager
def lock(path: Path, *, wait: bool):
    with path.open('a+b') as handle:
        handle.seek(0)
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_LOCK if wait else msvcrt.LK_NBLCK, 1)
        except OSError as exc:
            raise BlockingIOError('FreeHand: файл занят другим процессом') from exc
        try:
            yield
        finally:
            msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)


def bind_process_tree():
    """The last handle belongs to this Python process. Stop in Mecode closes it even on TerminateProcess."""
    class Limits(ctypes.Structure):
        _fields_ = [('process_time', ctypes.c_int64), ('job_time', ctypes.c_int64), ('flags', wintypes.DWORD),
                    ('min_ws', ctypes.c_size_t), ('max_ws', ctypes.c_size_t), ('process_count', wintypes.DWORD),
                    ('affinity', ctypes.c_size_t), ('priority', wintypes.DWORD), ('scheduling', wintypes.DWORD),
                    ('io_counters', ctypes.c_uint64 * 6), ('memory_limits', ctypes.c_size_t * 4)]

    kernel = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel.CreateJobObjectW.restype = wintypes.HANDLE
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    kernel.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    job = kernel.CreateJobObjectW(None, None)
    limits = Limits(flags=0x2000)  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not (job and kernel.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits))
            and kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess())):
        raise ctypes.WinError(ctypes.get_last_error())


def kill_tree(proc: subprocess.Popen):
    if proc.poll() is not None:
        return
    try:
        subprocess.run([str(Path(os.environ['SystemRoot']) / 'System32/taskkill.exe'), '/T', '/F', '/PID', str(proc.pid)],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW,
                       timeout=5, check=False)
    finally:
        proc.kill()
