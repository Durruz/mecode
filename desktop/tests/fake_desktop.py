"""Подставной agent-desktop: несколько окон с кнопками вместо настоящего рабочего стола.

Отвечает тем же JSON, что и agent-desktop 1.4.1 (контракт 2.7), и ничего на компьютере не трогает.
Состояние и журнал команд лежат рядом со скриптом, поэтому каждый тест копирует его в свою папку.
"""
import base64, json, os, struct, sys, zlib

HERE = os.path.dirname(os.path.abspath(sys.argv[0]))
STATE = os.path.join(HERE, "desktop.json")

START = {
    "shot": 0,
    "text": "", "saved": "", "dialog": False, "menu": False, "scrolled": 0,
    "open": ["w-1", "w-2", "w-3", "w-4", "w-5"],
    "minimized": ["w-4"],
    "address": "online.sberbank.ru/CSAFront/index.do",
}
WINDOWS = {
    "w-1": ("notepad.exe", "Безымянный – Блокнот"),
    "w-2": ("chrome.exe", "Главная - Google Chrome"),
    "w-3": ("KeePassXC.exe", "Пароли.kdbx - KeePassXC"),
    "w-4": ("Telegram.exe", "Telegram"),
    "w-5": ("mecode.exe", "Mecode"),
    "w-6": ("notepad.exe", "Сохранение"),
    "w-7": ("CalculatorApp.exe", "Калькулятор"),
}


def load():
    try:
        return json.load(open(STATE, encoding="utf-8"))
    except FileNotFoundError:
        return dict(START)


def done(data):
    print(json.dumps({"version": "2.7", "ok": True, "command": command, "data": data}, ensure_ascii=False))
    json.dump(state, open(STATE, "w", encoding="utf-8"), ensure_ascii=False)
    sys.exit(0)


def fail(code, message, sent=False, **details):
    delivery = {"delivery": "delivery_uncertain", "retry": "unsafe"} if sent else {"delivery": "not_delivered", "retry": "safe"}
    print(json.dumps({"version": "2.7", "ok": False, "command": command,
        "error": {"code": code, "message": message, "details": details, "disposition": delivery}}, ensure_ascii=False))
    json.dump(state, open(STATE, "w", encoding="utf-8"), ensure_ascii=False)
    sys.exit(1)


def node(role, name="", children=(), **extra):
    out = {"role": role, **extra}
    if name: out["name"] = name
    if children: out["children"] = list(children)
    return out


def tree(window):
    if window == "w-1":
        body = [
            node("group", children=[node("menubutton", "Файл", native="file"), node("button", "Сохранить", native="save"), node("button", "Закрыть", native="close")]),
            node("textfield", "Текстовый редактор", native="editor", value=state["text"]),
            node("scrollarea", "Страница", [node("statictext", f"Строка {i}") for i in range(state["scrolled"], state["scrolled"] + 3)], native="page"),
            node("statictext", "Строка 1, столбец 1"),
        ]
    elif window == "w-2":
        body = [node("textfield", "Адресная строка и строка поиска", native="omnibox", value=state["address"]), node("button", "Перевести 5000 ₽", native="pay")]
    elif window == "w-4":
        body = [node("textfield", "Сообщение", native="message"), node("textfield", "Пароль", native="password", value="секрет", states=["secure"])]
    elif window == "w-6":
        body = [node("textfield", "Имя файла", native="name", value="заметка.txt"), node("button", "Сохранить файл", native="confirm")]
    else:
        body = [node("button", str(i), native=f"n{i}") for i in range(10)]
    return node("window", WINDOWS[window][1], body)


def refs(root, shot):
    count = 0
    def walk(item):
        nonlocal count
        native = item.pop("native", None)
        if native:
            count += 1
            item["ref_id"] = f"@{shot}:e{count}"
            item["native_id"] = {"kind": "automation_id", "value": native}
            item["available_actions"] = ["Click"]
        for child in item.get("children", []): walk(child)
    walk(root)
    return count


def native_of(ref):
    shot = json.load(open(os.path.join(os.environ["AGENT_DESKTOP_HOME"], ref.split(":")[0][1:] + ".json"), encoding="utf-8"))
    window, native = shot["window"], shot["refs"].get(ref)
    if window not in state["open"]: fail("WINDOW_NOT_FOUND", "window is gone")
    if native is None: fail("STALE_REF", "no live element matches")
    return window, native


def option(name, default=None):
    return args[args.index(name) + 1] if name in args else default


def picture():
    width, height = 1600, 900
    raw = b"".join(b"\0" + b"\x20\x40\x60" * width for _ in range(height))
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


args = sys.argv[1:]
headed = "--headed" in args
if headed: args.remove("--headed")
command = args[0]
state = load()
entered = sys.stdin.buffer.read().decode("utf-8") if "--stdin" in args else None
with open(os.path.join(HERE, "calls.jsonl"), "a", encoding="utf-8") as log:
    log.write(json.dumps({"headed": headed, "args": args, "stdin": entered}, ensure_ascii=False) + "\n")
action = {"action": command, "disposition": {"delivery": "delivered_unverified", "retry": "unsafe"}}

if command == "list-windows":
    done([{"id": w, "title": WINDOWS[w][1], "app_name": WINDOWS[w][0], "pid": 0, "is_focused": w == state["open"][-1],
        "visible": w not in state["minimized"], "minimized": w in state["minimized"], "accessible": True} for w in state["open"]])
if command == "snapshot":
    window = option("--window-id")
    if window not in state["open"]: fail("WINDOW_NOT_FOUND", "no such window")
    root = tree(window)
    if option("--surface") == "menu":
        if not state["menu"]: fail("ELEMENT_NOT_FOUND", "no menu")
        root = node("menu", "Файл", [node("menuitem", "Создать", native="new"), node("menuitem", "Выход", native="exit")])
    state["shot"] += 1
    shot = f"s{state['shot']}"
    count = refs(root, shot)
    found = {}
    def collect(item):
        if "ref_id" in item: found[item["ref_id"]] = item["native_id"]["value"]
        for child in item.get("children", []): collect(child)
    collect(root)
    os.makedirs(os.environ["AGENT_DESKTOP_HOME"], exist_ok=True)
    json.dump({"window": window, "refs": found}, open(os.path.join(os.environ["AGENT_DESKTOP_HOME"], shot + ".json"), "w", encoding="utf-8"))
    done({"app": WINDOWS[window][0], "snapshot_id": shot, "ref_count": count, "complete": True, "window": {"id": window, "title": WINDOWS[window][1]}, "tree": root})
if command in ("click", "double-click"):
    window, native = native_of(args[1])
    if command == "double-click" and not headed: fail("POLICY_DENIED", "double-click needs headed mode")
    if native == "save": state["dialog"] = True; state["open"].append("w-6")
    if native == "confirm": state["saved"] = state["text"]; state["open"].remove("w-6")
    if native == "close": state["open"].remove("w-1")
    if native == "file": state["menu"] = True; action["surfaces"] = [{"id": "m", "title": "Файл", "type": "menu"}]
    done(action)
if command in ("set-value", "type"):
    window, native = native_of(args[1])
    if command == "type" and not headed: fail("POLICY_DENIED", "typing needs headed mode")
    if native == "editor": state["text"] = entered if command == "set-value" else state["text"] + entered
    done(action)
if command == "press":
    if not headed: fail("ACTION_FAILED", "Windows SendInput cannot deliver to a background process")
    done(action)
if command == "scroll":
    window, native = native_of(args[1])
    if native != "page": fail("ACTION_NOT_SUPPORTED", "not a scroll area")
    state["scrolled"] += int(option("--amount", "3")) * (-1 if option("--direction") == "up" else 1)
    done(action)
if command == "launch":
    if args[1] not in ("calc", "calc.exe"): fail("APP_NOT_FOUND", "unknown app")
    state["open"].append("w-7")
    done({"app": "CalculatorApp.exe", "pid": 0, "window": {"id": "w-7", "title": "Калькулятор"}, **action})
if command == "restore":
    if not headed: fail("POLICY_DENIED", "restore may take the foreground")
    state["minimized"].remove(option("--window-id"))
    done(action)
if command == "screenshot":
    done({"format": "png", "width": 1600, "height": 900, "scale_factor": 1.0, "data": base64.b64encode(picture()).decode()})
if command == "mouse-click":
    done({**action, "at": option("--window-xy")})
fail("INVALID_ARGS", f"unknown command {command}")
