"""Запускает проверку окна на отдельном рабочем столе Windows, чтобы она не мешала работать.

python desktop/tests/separate_desktop.py desktop/tests/access_stop_smoke.py

Окна этого стола не видны ни на экране, ни в Win+Tab и не забирают фокус. Всё запущенное
завершается вместе со сценарием и идёт с пониженным приоритетом.
"""
import ctypes
import msvcrt
import os
from pathlib import Path
import subprocess
import sys
from ctypes import wintypes

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "freehand"))
from freehand.runtime.windows import bind_process_tree

GENERIC_ALL = 0x10000000
STARTF_USESTDHANDLES = 0x100
FLAGS = 0x4000 | 0x08000000  # BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW


class Startup(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("reserved", wintypes.LPWSTR), ("desktop", wintypes.LPWSTR),
                ("title", wintypes.LPWSTR), ("place", wintypes.DWORD * 7), ("flags", wintypes.DWORD),
                ("show", wintypes.WORD), ("reserved2_size", wintypes.WORD), ("reserved2", ctypes.c_void_p),
                ("std", wintypes.HANDLE * 3)]


class Process(ctypes.Structure):
    _fields_ = [("process", wintypes.HANDLE), ("thread", wintypes.HANDLE), ("pid", wintypes.DWORD), ("tid", wintypes.DWORD)]


def main(arguments):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    user = ctypes.WinDLL("user32", use_last_error=True)
    user.CreateDesktopW.restype = wintypes.HANDLE
    user.CreateDesktopW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p]
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    kernel.CreateProcessW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.BOOL,
                                      wintypes.DWORD, ctypes.c_void_p, wintypes.LPCWSTR, ctypes.POINTER(Startup), ctypes.POINTER(Process)]
    bind_process_tree()
    name = f"mecode-tests-{os.getpid()}"
    # Стол живёт, пока открыт дескриптор. Если создать его не удалось, окна не запускаем вовсе.
    if not user.CreateDesktopW(name, None, None, 0, GENERIC_ALL, None):
        raise ctypes.WinError(ctypes.get_last_error())
    startup, process = Startup(desktop=f"WinSta0\\{name}", flags=STARTF_USESTDHANDLES), Process()
    startup.cb = ctypes.sizeof(startup)
    sys.stdout.flush()
    for index, stream in enumerate((sys.stdin, sys.stdout, sys.stderr)):
        handle = msvcrt.get_osfhandle(stream.fileno())
        os.set_handle_inheritable(handle, True)
        startup.std[index] = handle
    command = ctypes.create_unicode_buffer(subprocess.list2cmdline([sys.executable, *arguments]))
    if not kernel.CreateProcessW(None, command, None, None, True, FLAGS, None, None, ctypes.byref(startup), ctypes.byref(process)):
        raise ctypes.WinError(ctypes.get_last_error())
    # Короткое ожидание оставляет рабочим Ctrl+C.
    while kernel.WaitForSingleObject(process.process, 200) == 0x102:
        pass
    code = wintypes.DWORD()
    kernel.GetExitCodeProcess(process.process, ctypes.byref(code))
    return code.value


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
