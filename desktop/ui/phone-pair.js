"use strict";
// Привязка телефона: код с экрана компьютера приходит в ссылке из QR или его вводят руками.
const code = document.getElementById("code"), go = document.getElementById("go"), problem = document.getElementById("problem");
document.getElementById("title").textContent = tr("Вход в Mecode");
document.getElementById("hint").textContent = tr("На компьютере откройте «Настройки» → «Телефон» и нажмите «Подключить телефон».");
code.setAttribute("aria-label", tr("Код с компьютера"));
code.placeholder = "• • • • •";
go.textContent = tr("Войти");

async function enter(path = "pair", body = {code: code.value, name: deviceName()}) {
  go.disabled = true;
  problem.textContent = "";
  try {
    const reply = await fetch("/api/devices/" + path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body)});
    if (reply.ok) return location.replace("/" + location.search);
    problem.textContent = trCore((await reply.json().catch(() => null))?.error || tr("Компьютер не ответил. Попробуйте ещё раз."));
  } catch { problem.textContent = tr("Компьютер не ответил. Попробуйте ещё раз."); }
  go.disabled = false;
}
function deviceName() {
  const agent = navigator.userAgent, name = /iPhone|iPad|Android|Macintosh|Windows/.exec(agent)?.[0] || tr("Телефон");
  return name === "Macintosh" && navigator.maxTouchPoints > 1 ? "iPad" : name;
}
document.getElementById("form").addEventListener("submit", event => { event.preventDefault(); void enter(); });
// Страницу открыл бот: кто это, подписал Telegram, код не нужен. Скрипт Telegram не подключаем, данные стоят в адресе.
const signed = new URLSearchParams(location.hash.slice(1)).get("tgWebAppData"), given = decodeURIComponent(location.hash.slice(1));
if (signed) void enter("telegram", {data: signed});
else if (/^[A-Z0-9]{9}$/.test(given)) {
  history.replaceState(null, "", "/");
  code.value = given;
  void enter();
} else code.focus();
