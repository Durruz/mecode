"""Подставные Cloudflare и Telegram для сценария телефона: ничего не выходит за пределы этого компьютера.

Служба выдаёт адрес, как trycloudflare.com, а программа туннеля держит для него HTTPS и передаёт запросы Mecode.
Телефон изображает обычный Chromium: он узнаёт адрес из правила `rule()`.
"""
import ctypes
import hashlib
import hmac
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time
from urllib.parse import quote, urlencode

FRONT = "two-words.trycloudflare.com"
CLOUDFLARED = r'''import json, os, socket, ssl, sys, threading
home = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
credentials = json.loads(os.environ["TUNNEL_CRED_CONTENTS"])
if args[-2:] != ["run", credentials["TunnelID"]] or credentials["TunnelSecret"] in " ".join(args): sys.exit("не те аргументы")
target = int(args[args.index("--url") + 1].rsplit(":", 1)[1])
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(os.path.join(home, "cert.pem"), os.path.join(home, "key.pem"))
def pipe(a, b):
    try:
        while data := a.recv(65536): b.sendall(data)
    except OSError: pass
    for s in (a, b):
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass
def serve(client):
    try: client = context.wrap_socket(client, server_side=True)
    except (OSError, ssl.SSLError): return
    back = socket.create_connection(("127.0.0.1", target))
    threading.Thread(target=pipe, args=(client, back), daemon=True).start()
    pipe(back, client)
listener = socket.create_server(("127.0.0.1", 0))
with open(os.path.join(home, "port"), "w") as f: f.write(str(listener.getsockname()[1]))
print("2026 INF Registered tunnel connection connIndex=0", file=sys.stderr, flush=True)
while True: threading.Thread(target=serve, args=(listener.accept()[0],), daemon=True).start()
'''


def openssl():
    found = shutil.which("openssl")
    if found:
        return found
    for folder in Path(shutil.which("git") or "").resolve().parents:
        for name in ("mingw64/bin/openssl.exe", "usr/bin/openssl.exe"):
            if (folder / name).is_file():
                return str(folder / name)
    raise RuntimeError("Нужен openssl: он идёт вместе с Git для Windows")


class Cloudflare:
    def __init__(self, home):
        self.home = Path(home)
        self.home.mkdir(parents=True, exist_ok=True)
        script = self.home / "cloudflared.py"
        script.write_text(CLOUDFLARED, encoding="utf8")
        self.program = self.home / "cloudflared.cmd"
        self.program.write_text(f'@"{sys.executable}" -I -B -X utf8 "{script}" %*\r\n', encoding="utf8")
        subprocess.run([openssl(), "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "30",
                        "-keyout", str(self.home / "key.pem"), "-out", str(self.home / "cert.pem"), "-subj", f"/CN={FRONT}",
                        "-addext", f"subjectAltName=DNS:{FRONT}"], check=True, capture_output=True)
        ticket = {"id": "id-1", "hostname": FRONT, "account_tag": "tag", "secret": "c2VjcmV0", "name": "x"}

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                data = json.dumps({"success": True, "result": ticket}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.api = f"http://127.0.0.1:{server.server_port}/tunnel"

    @staticmethod
    def forget(data):
        """Убирает подставные ключи из хранилища Windows: они записаны под именем папки данных сценария."""
        name = hashlib.sha256(str(data).lower().encode()).hexdigest()
        for service in ("Cloudflare", "Telegram"):
            ctypes.WinDLL("advapi32").CredDeleteW(ctypes.c_wchar_p(f"Mecode/{service}/{name}"), 1, 0)

    def rule(self):
        return f"--host-resolver-rules=MAP {FRONT}:443 127.0.0.1:{(self.home / 'port').read_text()}"


class Telegram:
    """Подставной Telegram: отдаёт сообщения человека и запоминает всё, о чём его просит Mecode."""
    # Выдуманный. Из двух частей, чтобы сканер GitHub не принял его за настоящий.
    TOKEN = "123456:" + "AAF0123456789abcdefghijklmnopqrstuv"

    def __init__(self):
        self.asked, self.updates = [], []
        telegram = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                body, method = json.loads(self.rfile.read(int(self.headers["Content-Length"]))), self.path.rsplit("/", 1)[1]
                result = {"message_id": 1}
                if method == "getMe":
                    result = {"username": "vera_bot"}
                elif method == "getUpdates":
                    result, telegram.updates = telegram.updates, []
                    if not result:
                        time.sleep(0.1)
                else:
                    telegram.asked.append((method, body))
                data = json.dumps({"ok": True, "result": result}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(data)))
                try:
                    self.end_headers()
                    self.wfile.write(data)
                except (ConnectionAbortedError, ConnectionResetError, BrokenPipeError):
                    # Disconnecting the test bot cancels its pending long poll.
                    if method != "getUpdates":
                        raise

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.base = f"http://127.0.0.1:{server.server_port}"

    def write(self, user, text):
        self.updates.append({"update_id": int(time.time() * 1000), "message": {
            "text": text, "from": {"id": user, "first_name": "Вера"}, "chat": {"id": user, "type": "private"}}})

    def page(self, user):
        """Адрес, который открывает кнопка в боте: кто её нажал, подписывает Telegram."""
        fields = {"auth_date": str(int(time.time())), "query_id": "AAF+q", "user": json.dumps({"id": user, "first_name": "Вера"}, ensure_ascii=False)}
        key = hmac.new(b"WebAppData", self.TOKEN.encode(), hashlib.sha256).digest()
        line = "\n".join(f"{name}={fields[name]}" for name in sorted(fields))
        data = urlencode({**fields, "hash": hmac.new(key, line.encode(), hashlib.sha256).hexdigest()})
        return f"https://{FRONT}/#tgWebAppData={quote(data, safe='')}&tgWebAppVersion=8.0&tgWebAppPlatform=ios"
