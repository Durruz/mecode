"""Все сценарии окна на собранной программе, несколько сразу, на отдельном рабочем столе.

python desktop/tests/run_windows.py                  все сценарии
python desktop/tests/run_windows.py commands orbit   только выбранные

Программу берёт из desktop/target/release/mecode.exe или из MECODE_TEST_EXE. Журналы и снимки остаются в target/window-tests.
С MECODE_TEST_INSTALL=1 сценарий essentials по-настоящему ставит программы через WinGet: только для одноразовых машин.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
import time

TESTS = Path(__file__).resolve().parent
ROOT = TESTS.parents[1]
LOGS = ROOT / "target" / "window-tests"
INSTALL = "essentials" if os.environ.get("MECODE_TEST_INSTALL") else None  # меняет программы и PATH всей машины
# По одному и в этом порядке, после остальных. codex_context измеряет задержки, а holiday_play водит мышью
# в реальном времени: соседние окна исказили бы результат.
ALONE = ["holiday_play", "codex_context"] + ([INSTALL] if INSTALL else [])
NEEDS = {"runtime": "MECODE_TEST_LLAMA"}  # сценарий -> переменная с внешней программой
LIMIT = 150
INSTALL_LIMIT = 1500  # сам сценарий ждёт программы до 600 с и каждого агента до 300 с
# На сервере GitHub нет ни пользователя, ни его оконной станции: отдельный стол не нужен и не работает.
LAUNCHER = [] if os.environ.get("GITHUB_ACTIONS") == "true" else [str(TESTS / "separate_desktop.py")]
PROGRAM = Path(os.environ.get("MECODE_TEST_EXE") or ROOT / "desktop/target/release/mecode.exe").resolve()


def run(name):
    started = time.monotonic()
    log = LOGS / f"{name}.log"
    limit = INSTALL_LIMIT if name == INSTALL else LIMIT
    with log.open("wb") as output:
        try:
            code = subprocess.run([sys.executable, *LAUNCHER, str(TESTS / f"{name}_smoke.py")],
                                  cwd=ROOT, stdout=output, stderr=subprocess.STDOUT, timeout=limit,
                                  env={**os.environ, "MECODE_TEST_EXE": str(PROGRAM), "PYTHONIOENCODING": "utf-8", "PYTHONUTF8": "1"}).returncode
        except subprocess.TimeoutExpired:
            code = f"не уложился в {limit} с"
    return name, code, round(time.monotonic() - started), log


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("names", nargs="*")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--retries", type=int, default=0, help="повторы упавших сценариев по одному")
    parser.add_argument("--skip", nargs="*", default=[])
    options = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    if not PROGRAM.exists():
        sys.exit(f"Сначала соберите программу: {PROGRAM} не найден")
    LOGS.mkdir(parents=True, exist_ok=True)
    names = options.names or sorted(path.name.removesuffix("_smoke.py") for path in TESTS.glob("*_smoke.py"))
    for name, variable in NEEDS.items():
        if name in names and not os.environ.get(variable):
            names.remove(name)
            print(f"пропущен {name}: нужна переменная {variable}")
    names = [name for name in names if name not in options.skip]
    failed = []

    def report(result):
        name, code, seconds, log = result
        print(f"{'ok  ' if code == 0 else 'FAIL'} {name} · {seconds} с" + ("" if code == 0 else f" · {code}"), flush=True)
        if name == INSTALL:
            print(log.read_text("utf-8", "replace"), flush=True)
        if code != 0:
            failed.append(result)

    with ThreadPoolExecutor(options.jobs) as pool:
        for result in pool.map(run, [name for name in names if name not in ALONE]):
            report(result)
    for name in ALONE:
        if name in names:
            report(run(name))
    for _ in range(options.retries):
        # Установку не повторяем: во второй раз программы уже на месте, и поломка осталась бы незамеченной.
        again, failed = [r for r in failed if r[0] != INSTALL], [r for r in failed if r[0] == INSTALL]
        for name, _, _, log in again:
            # Повтор перепишет журнал, а причина редкого падения видна только в первом.
            first = log.replace(log.with_name(f"{name}-first.log"))
            print(f"повтор {name}, в первый раз:\n" + first.read_text("utf-8", "replace")[-3000:], flush=True)
            report(run(name))
    for name, _, _, log in failed:
        text = log.read_text("utf-8", "replace")
        print(f"\n==== {name}\n" + text[-3000:])
        if os.environ.get("GITHUB_ACTIONS") == "true":
            # Сводка запуска видна без входа в GitHub, журнал нет.
            tail = text[-1500:].replace("%", "%25").replace("\r", "").replace("\n", "%0A")
            print(f"::error title=Сценарий {name}::{tail}", flush=True)
    print(f"\nПрошло {len(names) - len(failed)} из {len(names)}")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
