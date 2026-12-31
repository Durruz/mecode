"use strict";
// Окно Mecode в браузере телефона. Подключается первым и только там (crates/mecode-server/src/phone.rs):
// вместо Tauri команды уходят на компьютер, вход держит cookie.
window.MECODE_PHONE = true;
window.MECODE_API = location.origin;
window.MECODE_OPEN_ROOM = new URLSearchParams(location.search).get("room");
document.documentElement.classList.add("phone");
// Настройку проходят на компьютере. Язык до первого ответа компьютера берём у телефона.
if (!localStorage.getItem("mecode.language")) localStorage.setItem("mecode.language", (navigator.languages || []).some(tag => /^ru/i.test(tag)) ? "ru" : "en");
localStorage.setItem("mecode.setup.completed", "phone");

{
  // Внутри Telegram: на всю высоту, а движение вниз по ленте и доске не закрывает окно.
  const telegram = window.TelegramWebviewProxy;
  for (const [name, body] of telegram ? [["web_app_ready", {}], ["web_app_expand", {}], ["web_app_setup_swipe_behavior", {allow_vertical_swipe: false}]] : []) telegram.postEvent(name, JSON.stringify(body));
  if (location.hash.includes("tgWebApp")) history.replaceState(null, "", location.pathname + location.search);
}
{
  const send = window.fetch.bind(window);
  // Доступ отозвали на компьютере: вместо ошибок показываем вход.
  window.fetch = async (...request) => {
    const reply = await send(...request);
    if (reply.status === 401) location.replace("/" + location.search);
    return reply;
  };
  const invoke = async (cmd, args = {}) => {
    // Ссылки открывает телефон, а не компьютер.
    if (cmd === "settings_open_url") return void window.open(args.url, "_blank", "noopener");
    const reply = await fetch("/api/app/command", {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify({cmd, args})});
    const body = await reply.json().catch(() => null);
    if (!reply.ok) throw body?.error || String(reply.status);
    return body;
  };
  window.__TAURI__ = {core: {invoke, Channel: class { onmessage = null; }}};
}
