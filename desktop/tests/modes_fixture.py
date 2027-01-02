"""Подставные Claude, Codex и модель через API для сценариев «С проверкой», «Команда» и «Автопилот».

У всех троих одно поведение (BRAIN), различается только способ разговора с Mecode. Всё, что агенту прислали,
попадает в журнал (`Agents.asked`): по нему видно, какие инструкции дал режим и на каком они языке.

Слова в задаче управляют имитацией:
СПРОСИ / ASK    сначала задать вопрос с вариантами;
СБОЙ / CRASH    закончить ход ошибкой, а в «Команде» ещё и бросить начатый файл. Тот, кому часть передали, справится;
ЖДИ / WAIT      не отвечать, пока не остановят;
УЧТИ / NOTE     в ответ на сообщение только согласиться, файлы не трогать;
НЕ ПОДХОДИТ / REJECT  проверяющий команды всегда недоволен.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

BRAIN = r'''
import json, os, re, time

def log(home, **row):
    # Исполнители команды пишут одновременно из разных процессов: у каждой записи свой файл.
    with open(os.path.join(home, f"asked-{time.time_ns()}-{os.getpid()}.json"), "w", encoding="utf8") as f:
        json.dump(row, f, ensure_ascii=False)

class Crash(Exception): pass

def gate(home, who):
    """Шлагбаум: пока он опущен, агент работает и не отвечает. Так видно каждую стадию (см. Agents.hold)."""
    until = time.monotonic() + 60
    while os.path.exists(os.path.join(home, "hold-" + who)) and time.monotonic() < until: time.sleep(.02)

def think(prompt, write):
    """Ответ на просьбу. `write(путь, текст)` меняет файл, если агенту это разрешено."""
    english = not re.search("[а-яё]", prompt, re.I)
    say = lambda russian, other: other if english else russian
    # Модели через API вместе с просьбой приходит прошлый разговор: смотрим только на последнее сообщение.
    last = re.split(r"\[(?:user|system)\]:", prompt)[-1]
    last = re.split("Это делают другие|Others do this", last)[0]
    if re.search("ЖДИ|WAIT", last): time.sleep(40)
    if re.search("СБОЙ|CRASH", last) and not re.search("начинал другой исполнитель|started this part", prompt):
        half = re.search(r"(?:Твои файлы|Your files): ([\w./-]*\w)", prompt)
        if half: write(half.group(1), "half\n")
        raise Crash(say("HTTP 400: no details", "HTTP 400: no details") if half else say("сервер не отвечает", "the server is down"))
    if re.search("УЧТИ|NOTE", last) and "<mecode_" not in last: return say("Хорошо, учту.", "Fine, I will keep it in mind.")
    if "<mecode_review" in last:
        found = [] if 'round="1"' not in last else [
            {"file": "total.js:1", "text": say("Пустой список даёт NaN вместо нуля", "An empty list gives NaN instead of zero"), "n": None},
            {"file": "total.js:1", "text": say("Название функции слишком общее", "The function name is too generic"), "n": None}]
        return json.dumps({"summary": say("Проверил файл total.js.", "I checked total.js."), "opened": True, "findings": found}, ensure_ascii=False)
    if "<mecode_fix" in last:
        write("total.js", "fixed\n")
        note = say("название задано в задаче", "the task sets the name")
        return say("Пустой список теперь даёт ноль.", "An empty list now gives zero.") + '\n```mecode-fixes\n{"items":[{"n":1,"status":"fixed"},{"n":2,"status":"disputed","note":"' + note + '"}]}\n```'
    if "<mecode_persistent_round>" in last:
        step = int(re.search(r"(?:Шаг|Step) (\d+) ", last).group(1)); run = re.search(r'"run_id":"([^"]+)"', last).group(1)
        if re.search("СПРОСИ|ASK", last) and step == 1:
            return say("Нужно решение.", "I need a decision.") + '\n```mecode-question\n' + json.dumps({"question": say("Какой цвет?", "Which colour?"), "options": [say("Синий", "Blue"), say("Белый", "White")]}, ensure_ascii=False) + '\n```'
        write(f"step-{step}.txt", "ok\n")
        done = say(f"Сделано: записан step-{step}.txt.", f"Done: step-{step}.txt is written.")
        if step < 3: return done
        return done + '\n```mecode-persistent\n' + json.dumps({"run_id": run, "status": "done", "summary": say("Три файла на месте, все перечитал.", "All three files are in place, I reread them.")}, ensure_ascii=False) + '\n```'
    if re.search("Ты главный|You are the lead", prompt):
        # Команда до цели: сначала состав и задания, в следующих кругах исправление тому, чья часть не прошла проверку.
        if re.search("Круг \\d+ из|Round \\d+ of", prompt):
            rows = [{"step": 1, "title": say("Сумма", "Total"), "instruction": say("ИСПРАВЬ сумму для пустого списка.", "REPAIR the total of an empty list."), "files": ["a.js"]}]
        else:
            rows = [{"agent": "codex", "level": "simple", "title": say("Сумма", "Total"), "instruction": say("Напиши a.js с функцией суммы.", "Write a.js with the sum function."), "files": ["a.js"]},
                {"agent": "codex", "level": "usual", "title": say("Скидка", "Discount"), "instruction": say("Напиши b.js со скидкой.", "Write b.js with the discount."), "files": ["b.js"]}]
        return "```json\n" + json.dumps(rows, ensure_ascii=False) + "\n```"
    if re.search("Раздели работу между исполнителями|Split the work between the workers", prompt):
        parts = [say("Напиши a.js с функцией суммы.", "Write a.js with the sum function."), say("Напиши b.js со скидкой.", "Write b.js with the discount.")]
        titles = [say("Сумма", "Total"), say("Скидка", "Discount")]
        rows = [{"step": 2 + i, "title": titles[i], "instruction": text, "files": ["ab"[i] + ".js"]} for i, text in enumerate(parts)]
        return say("Проект посмотрел, части независимы.", "I looked at the project, the parts are independent.") + "\n```json\n" + json.dumps(rows, ensure_ascii=False) + "\n```"
    if "MECODE_REVIEW: PASS" in prompt:
        if "+fixed" in prompt and not re.search("НЕ ПОДХОДИТ|REJECT", prompt):
            return "MECODE_REVIEW: PASS\n" + say("Обе части сходятся.", "Both parts fit together.")
        return "MECODE_REVIEW: CHANGES\n" + say("b.js: скидка не учитывает пустую корзину.", "b.js: the discount ignores an empty cart.")
    if re.search("оставил замечания|left these findings", prompt):
        write("b.js", "fixed\n")
        return say("Скидка на пустую корзину исправлена.", "The discount for an empty cart is fixed.")
    mine = re.search(r"(?:Твои файлы|Your files): ([\w./-]*\w)", prompt)
    if mine:
        write(mine.group(1), "fixed\n" if re.search("ИСПРАВЬ|REPAIR", prompt) else "draft\n")
        return say(f"Готов {mine.group(1)}, проверил запуском.", f"{mine.group(1)} is ready, I ran it.")
    if re.search("СПРОСИ|ASK", last) and not re.search("Синий|Blue", last):
        return say("Нужно решение.", "I need a decision.") + '\n```mecode-question\n' + json.dumps({"question": say("Какой цвет?", "Which colour?"), "options": [say("Синий", "Blue"), say("Белый", "White")]}, ensure_ascii=False) + '\n```'
    write("total.js", "draft\n")
    return say("Добавил функцию total в файл total.js.", "Added the total function to total.js.")
'''

CLAUDE = r'''
import json, os, sys
HOME = os.path.dirname(os.path.abspath(sys.argv[0])); args = sys.argv[1:]
exec(open(os.path.join(HOME, "brain.py"), encoding="utf8").read())
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def after(flag): return args[args.index(flag) + 1] if flag in args else ""
def turn(text):
    log(HOME, who="claude", system=after("--append-system-prompt"), prompt=text, mode=after("--permission-mode"), schema="--json-schema" in args, cwd=os.getcwd())
    send({"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"})
    def write(path, body):
        if after("--permission-mode") == "dontAsk": raise Crash("write in read-only mode")
        open(path, "w", encoding="utf8").write(body)
        send({"type":"assistant","message":{"content":[{"type":"tool_use","id":"w","name":"Write","input":{"file_path":os.path.abspath(path),"content":"x"}}],"usage":{"input_tokens":1000}}})
        send({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"w","content":"ok"}]}})
    try:
        answer = think(text, write)
        gate(HOME, "claude")
    except Crash as error:
        send({"type":"result","subtype":"success","is_error":True,"result":str(error)}); sys.exit(1)
    send({"type":"assistant","message":{"content":[{"type":"text","text":answer}],"usage":{"input_tokens":1000}}})
    send({"type":"result","subtype":"success","is_error":False,"usage":{"input_tokens":12000,"output_tokens":300},"modelUsage":{"m":{"contextWindow":1000000}}})
if "-p" in args and "haiku" not in args:
    if "--input-format" in args:
        for line in sys.stdin:
            m = json.loads(line)
            if m["type"] == "user": turn(m["message"]["content"])
    else: turn(sys.stdin.read())
'''

CODEX = r'''
import json, os, sys
HOME = os.path.dirname(os.path.abspath(sys.argv[0]))
exec(open(os.path.join(HOME, "brain.py"), encoding="utf8").read())
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def note(m, p): send({"method":m,"params":{"threadId":"s","turnId":"t",**p}})
if sys.argv[1:2] != ["app-server"]: print("codex-fixture"); sys.exit()
rules, box, cwd = "", "", os.getcwd()
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); method = m.get("method"); p = m.get("params") or {}
    if i is None: continue
    if method in ("thread/start", "thread/resume"):
        rules, box, cwd = p.get("developerInstructions") or rules, p["sandbox"], p.get("cwd") or cwd
        kind = {"read-only":"readOnly","workspace-write":"workspaceWrite","danger-full-access":"dangerFullAccess"}[box]
        send({"id":i,"result":{"thread":{"id":"s"},"sandbox":{"type":kind},"approvalPolicy":p["approvalPolicy"],"approvalsReviewer":p["approvalsReviewer"]}})
    elif method == "model/list": send({"id":i,"result":{"data":[{"id":"gpt-test","isDefault":True}]}})
    elif method == "account/read": send({"id":i,"result":{"account":{"type":"chatgpt"}}})
    elif method == "turn/start":
        send({"id":i,"result":{"turn":{"id":"t"}}})
        text = p["input"][0]["text"]
        log(HOME, who="codex", system=rules, prompt=text, mode=box, schema="outputSchema" in p, cwd=cwd)
        def write(path, body):
            if box == "read-only": raise Crash("write in read-only mode")
            open(os.path.join(cwd, path), "w", encoding="utf8").write(body)
            note("item/completed", {"item":{"type":"fileChange","id":"f","status":"completed","changes":[{"path":path,"kind":{"type":"add"},"diff":""}]}})
        try:
            answer = think(text, write)
            gate(HOME, "codex")
        except Crash as error:
            note("turn/completed", {"turn":{"id":"t","status":"failed","error":{"message":str(error)}}}); continue
        note("item/completed", {"item":{"type":"agentMessage","id":"m","text":answer}})
        note("thread/tokenUsage/updated", {"tokenUsage":{"total":{"totalTokens":12300},"last":{"totalTokens":12300,"inputTokens":12000,"cachedInputTokens":0,"outputTokens":300},"modelContextWindow":258400}})
        note("turn/completed", {"turn":{"id":"t","status":"completed"}})
    else: send({"id":i,"result":{}})
'''


def program(home, name):
    """Программа на Rust, которая запускает имитацию на Python: пакетный файл испортил бы кавычки в аргументах."""
    script = json.dumps(str(Path(home) / f"{name}.py"))
    return ('fn main(){let s=std::process::Command::new(' + json.dumps(sys.executable) + ').args(["-I","-B","-X","utf8",' + script
            + ']).args(std::env::args_os().skip(1)).status().unwrap();std::process::exit(s.code().unwrap_or(1));}')


class Agents:
    """`home` — временная папка: в ней лежат имитации и журнал. `url` — адрес модели через API."""

    def __init__(self, home):
        self.home = Path(home)
        self.home.mkdir(parents=True, exist_ok=True)
        for name, text in (("brain", BRAIN), ("claude", CLAUDE), ("codex", CODEX)):
            (self.home / f"{name}.py").write_text(text, encoding="utf8")
        self.claude, self.codex = program(home, "claude"), program(home, "codex")
        brain = {}
        exec(BRAIN, brain)

        class Model(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if (Path(home) / "refuse").exists():  # сервис перегружен: 429 без Retry-After и без объяснения
                    self.send_response(429)
                    self.send_header("Content-Length", "0")
                    return self.end_headers()
                tools = [tool["function"]["name"] for tool in body.get("tools", [])]
                prompt, used = body["messages"][1]["content"], sum(m["role"] == "tool" for m in body["messages"])
                files = []
                status, message = 200, {"role": "assistant", "content": None}
                try:
                    message["content"] = brain["think"](prompt, lambda path, text: files.append((path, text)))
                except brain["Crash"]:
                    status = 503
                if not used:
                    brain["log"](str(home), who="api", system=body["messages"][0]["content"], prompt=prompt, tools=tools, key=self.headers.get("Authorization"))
                call = lambda name, **values: message.update(content=None, tool_calls=[{"id": "c", "type": "function", "function": {"name": name, "arguments": json.dumps(values)}}])
                if used or not tools:
                    brain["gate"](str(home), "api")
                if status == 200 and not used:
                    if files and "write_file" in tools:
                        call("write_file", path=files[0][0], content=files[0][1])
                    elif not files and "read_file" in tools:
                        call("list_files", path=".")
                data = json.dumps({"choices": [{"message": message, "finish_reason": "stop"}], "usage": {"prompt_tokens": 1200, "completion_tokens": 60}}).encode()
                try:
                    self.send_response(status)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data)
                except OSError:
                    pass  # ход остановили, ответ никто не ждёт

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"

    def hold(self, *who):
        """Опускает шлагбаум перед названными агентами (claude, codex, api) и поднимает перед остальными."""
        for name in ("claude", "codex", "api"):
            path = self.home / f"hold-{name}"
            path.touch() if name in who else path.unlink(missing_ok=True)

    def refuse(self, on=True):
        """Модель через API отвечает «слишком много запросов», пока не разрешат."""
        path = self.home / "refuse"
        path.touch() if on else path.unlink(missing_ok=True)

    def asked(self):
        return [json.loads(path.read_text("utf8")) for path in sorted(self.home.glob("asked-*.json"))]


class Window:
    """Окно с тремя подставными агентами: Claude, Codex и модель DeepSeek через API."""

    def __init__(self, page, folder, agents, english=False):
        self.page, self.folder, self.agents, self.english = page, folder, agents, english
        self.shots = Path("target/window-tests")
        self.name = Path(sys.argv[0]).stem.removesuffix("_smoke")
        self.errors = []
        page.on("pageerror", lambda e: self.errors.append(e.stack or str(e)))
        page.set_default_timeout(15000)
        page.locator("#chat-mode").wait_for(state="attached")
        self.wait("typeof connected !== 'undefined' && connected && ['claude','codex'].every(id=>providerInfo.get(id)?.enabled)")
        page.locator("#setup-wizard").get_by_text("Skip" if english else "Пропустить", exact=True).click()
        page.evaluate("setupSave(setupAskedKey, Object.keys(setupEssentials))")
        self.api = page.evaluate("""async base=>{const id=await settingInvoke('chat_save',{connection:{id:null,name:'DeepSeek',alias:'deep',base_url:base,
            models:['deep-chat','deep-reasoner'],key:null,remove_key:false}});await loadAcpProfiles();return id}""", agents.url)
        page.evaluate("chooseDesign('clay')")
        page.set_viewport_size({"width": 1360, "height": 940})

    def wait(self, expression, arg=None, seconds=20):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            value = self.page.evaluate(expression, arg)
            if value:
                return value
            self.page.wait_for_timeout(40)
        state = self.page.evaluate("JSON.stringify({pair:rooms.get(activeId)?.pair,persistent:rooms.get(activeId)?.persistent,busy:rooms.get(activeId)?.busy})")
        raise AssertionError((expression, self.errors, self.page.locator("#inline-error").inner_text(), state, self.page.locator("#mode-run").inner_text()))

    def chat(self, name, git=True, **access):
        """Новый чат в новой папке. По умолчанию Claude правит файлы, Codex с полным доступом."""
        project = self.folder.parent / name
        project.mkdir()
        if git:
            run = lambda *args: subprocess.run(["git", "-c", "user.name=QA", "-c", "user.email=qa@localhost", "-c", "commit.gpgSign=false", *args], cwd=project, check=True, capture_output=True)
            run("init", "-q")
            run("commit", "--allow-empty", "-qm", "base")
        room = self.page.evaluate("folder=>createQuickChat(folder)", str(project))
        self.page.evaluate("""async([id,access])=>{for(const [agent,permission] of Object.entries(access))await persistAgent(id,agent,{...rooms.get(id).agents[agent],permission})}""",
                           [room, {"claude": "edits", "codex": "full", **access}])
        return room, project

    def mode(self, key):
        self.page.locator("#chat-mode").click()
        self.page.locator(f"#chat-mode-menu [data-mode={key}]").click()

    def role(self, card, agent):
        """Открывает карточку роли и выбирает агента."""
        self.page.locator(f'#mode-setup .mode-card[data-key="{card}"]').click()
        self.page.locator("#composer-role-panel .mode-agent", has_text=agent).click()
        self.page.keyboard.press("Escape")

    def allow(self, warning, button):
        """Предупреждение о доступе исчезает после кнопки рядом с ним."""
        gap = self.page.locator("#mode-setup .mode-gap")
        assert warning in gap.inner_text(), gap.inner_text()
        gap.get_by_role("button", name=button, exact=True).click()
        self.wait("!document.querySelector('#mode-setup .mode-gap')")

    def answer(self, option):
        """Отвечает на вопрос агента готовым вариантом."""
        self.page.locator("#feed .agent-question").last.get_by_role("button", name=option, exact=True).click()
        self.page.locator("#draft").press("Enter")

    def setup(self):
        """Карточки настройки: кто и что делает."""
        return self.page.locator("#mode-setup .mode-card").evaluate_all("cards=>cards.map(card=>card.querySelector('strong').textContent+' '+card.querySelector('small').textContent)")

    def cards(self):
        """Карточки хода: имя и состояние."""
        return self.page.locator("#mode-run .mode-card").evaluate_all("cards=>cards.map(card=>card.querySelector('strong').textContent+' '+(card.dataset.state||''))")

    def title(self, text, seconds=20):
        self.wait("text=>[...document.querySelectorAll('#mode-run h3')].some(title=>title.textContent===text)", text, seconds)

    def send(self, text):
        self.page.locator("#draft").fill(text)
        self.page.locator("#draft").press("Enter")

    def press(self, label, place="#mode-run"):
        self.page.locator(place).get_by_role("button", name=label, exact=True).last.click()

    def result(self, count=1, seconds=30):
        """Последняя карточка итога, когда их стало `count`."""
        self.wait("count=>document.querySelectorAll('#feed .mode-result').length>=count", count, seconds)
        card = self.page.locator("#feed .mode-result").last
        card.scroll_into_view_if_needed()
        return card

    def shot(self, name):
        self.shots.mkdir(parents=True, exist_ok=True)
        self.page.wait_for_timeout(220)
        self.page.screenshot(path=str(self.shots / f"{self.name}-{name}.png"), animations="disabled")

    def narrow(self, place):
        """Ничего не вылезает за край ни при одной ширине окна."""
        for width in (900, 640, 390):
            self.page.set_viewport_size({"width": width, "height": 860})
            self.page.wait_for_timeout(150)
            wide = self.page.evaluate("place=>[...document.querySelectorAll(place)].filter(el=>el.checkVisibility()&&el.scrollWidth>el.clientWidth+1).map(el=>el.className)", place)
            assert not wide, (width, wide)
        self.shot("narrow")
        self.page.set_viewport_size({"width": 1360, "height": 940})

    def clean(self):
        """В ленте нет служебных блоков и просьб агентам."""
        text = self.page.locator("#feed").inner_text()
        assert "mecode-" not in text and "mecode_" not in text and "MECODE_" not in text, text


def run(check, english=False):
    """Запускает сценарий `check(window)` на собранной программе."""
    import browser_smoke
    with tempfile.TemporaryDirectory(prefix="mecode-modes-", ignore_cleanup_errors=True) as home:
        agents = Agents(home)

        def ready(page, folder, _url):
            window = Window(page, folder, agents, english)
            check(window)
            assert not window.errors, window.errors

        browser_smoke.check = ready
        browser_smoke.run(claude_fixture=agents.claude, codex_cli=agents.codex, codex_server=True, language="en-US" if english else "ru")
