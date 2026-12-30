"use strict";
// Привязка телефона: код с экрана компьютера приходит в ссылке из QR или его вводят руками.
const code = document.getElementById("code"), go = document.getElementById("go"), problem = document.getElementById("problem");
document.getElementById("title").textContent = tr("Вход в Mecode");
document.getElementById("hint").textContent = tr("На компьютере откройте «Настройки» → «Телефон» и нажмите «Подключить телефон».");
code.setAttribute("aria-label", tr("Код с компьютера"));
code.placeholder = "• • • • •";
go.textContent = tr("Войти");

async function enter() {
  go.disabled = true;
  problem.textContent = "";
  try {
    const reply = await fetch("/api/devices/pair", {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify({code: code.value, name: deviceName()})});
    if (reply.ok) return location.replace("/");
    problem.textContent = trCore((await reply.json().catch(() => null))?.error || tr("Компьютер не ответил. Попробуйте ещё раз."));
  } catch { problem.textContent = tr("Компьютер не ответил. Попробуйте ещё раз."); }
  go.disabled = false;
}
function deviceName() {
  const agent = navigator.userAgent, name = /iPhone|iPad|Android|Macintosh|Windows/.exec(agent)?.[0] || tr("Телефон");
  return name === "Macintosh" && navigator.maxTouchPoints > 1 ? "iPad" : name;
}
document.getElementById("form").addEventListener("submit", event => { event.preventDefault(); void enter(); });
const given = decodeURIComponent(location.hash.slice(1));
if (/^[A-Z0-9]{9}$/.test(given)) {
  history.replaceState(null, "", "/");
  code.value = given;
  void enter();
} else code.focus();
