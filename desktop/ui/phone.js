"use strict";
// Настройки → Телефон: то же окно Mecode в браузере телефона. Вход, адрес и список команд держит приложение (phone.rs).
const phoneStages = {
  starting: tr("Получаем адрес. Обычно это несколько секунд."), missing: tr("Нужна бесплатная программа cloudflared: она соединяет телефон с этим компьютером. Mecode скачает её со страницы Cloudflare на GitHub, это около 50 МБ."),
  publishing: tr("Cloudflare публикует новый адрес. Так бывает только в первый раз, обычно это несколько минут. QR-код появится, когда адрес заработает."),
  failed: tr("Адрес не получен. Mecode пробует снова."), on: tr("Готово, можно подключать телефон.")
};

function qrCanvas(rows, label = tr("QR-код для входа с телефона")) {
  const size = Math.max(3, Math.floor(232 / (rows.length + 8))), canvas = node("canvas", "phone-qr"), side = (rows.length + 8) * size;
  canvas.width = canvas.height = side;
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", label);
  const draw = canvas.getContext("2d");
  draw.fillStyle = "#fff";
  draw.fillRect(0, 0, side, side);
  draw.fillStyle = "#111";
  rows.forEach((row, y) => row.forEach((dark, x) => { if (dark) draw.fillRect((x + 4) * size, (y + 4) * size, size, size); }));
  return canvas;
}

// Человек за компьютером: бот в Telegram не повторяет то, что и так видно в окне.
if (window.__TAURI__?.core?.invoke && !window.MECODE_PHONE) {
  let told = -Infinity;
  const here = () => {
    if (performance.now() - told < 30000) return;
    told = performance.now();
    void settingInvoke("phone_here").catch(() => {});
  };
  for (const type of ["pointerdown", "pointermove", "keydown", "wheel"]) addEventListener(type, here, {capture: true, passive: true});
}

async function renderPhoneSettings(page) {
  const host = node("div");
  page.append(host);
  let state = await settingInvoke("phone_status"), code = null, timer = 0;
  const attempt = async (button, work) => {
    if (button) button.disabled = true;
    try { await work(); showError("settings-error", null); }
    catch (error) { showError("settings-error", error); }
    finally { if (button) button.disabled = false; }
  };

  const toggle = node("input", "bb-switch");
  toggle.type = "checkbox";
  toggle.setAttribute("role", "switch");
  toggle.setAttribute("aria-label", tr("Открывать Mecode с телефона"));
  toggle.addEventListener("change", () => attempt(toggle, async () => {
    try { state = await settingInvoke("phone_switch", {on: toggle.checked}); }
    finally { draw(); }
  }));
  const install = settingsButton(tr("Установить cloudflared"), () => attempt(install, async () => {
    install.textContent = tr("Устанавливаем…");
    try { await settingInvoke("phone_install"); }
    finally { install.textContent = tr("Установить cloudflared"); }
  }), "bb-button");
  const connect = settingsButton(tr("Подключить телефон"), () => attempt(connect, async () => {
    code = {...await settingInvoke("phone_code"), until: Date.now() + 300000};
    draw();
  }), "bb-button");
  const pairing = node("div", "phone-pairing"), devices = node("div");
  const status = bbRow("", "", null), access = bbCard(tr("То же окно, что на компьютере"),
    bbRow(tr("Открывать Mecode с телефона"), tr("Чаты, доска, режимы, изменения и настройки. Компьютер должен быть включён, а Mecode открыт."), toggle), status, pairing);
  host.append(access);

  const address = node("input", "bb-input");
  address.type = "url";
  address.placeholder = "https://mecode.example.com";
  address.setAttribute("aria-label", tr("Свой адрес"));
  const keep = settingsButton(tr("Сохранить"), () => attempt(keep, async () => {
    state = await settingInvoke("phone_address", {address: address.value.trim()});
    address.value = state.own;
    draw();
  }), "bb-button");
  const line = node("div", "phone-address");
  line.append(address, keep);
  host.append(bbCard(tr("Свой адрес"), bbRow(tr("Домен в Cloudflare с кодом на почту"),
    tr`Не обязательно. Направьте туннель на http://127.0.0.1:${state.port}, а в Cloudflare Access включите вход по коду на почту. Пустое поле — адрес выдаст Cloudflare.`, line)));

  // Бот: та же страница открывается внутри Telegram, хозяина подтверждает подпись Telegram.
  const bot = bbCard("Telegram"), botBody = bot.querySelector(".bb-card-body"), token = node("input", "bb-input");
  token.type = "password";
  token.autocomplete = "off";
  token.placeholder = "123456789:AAF…";
  token.setAttribute("aria-label", tr("Токен бота"));
  const telegram = (action, token) => settingInvoke("phone_telegram", {action, token}).then(next => { state = next; draw(); });
  const plug = settingsButton(tr("Подключить"), () => attempt(plug, async () => { await telegram("connect", token.value.trim()); token.value = ""; }), "bb-button");
  const renew = settingsButton(tr("Новая ссылка"), () => attempt(renew, () => telegram("invite")), "bb-button");
  const unplug = settingsButton(tr("Отключить"), () => attempt(unplug, async () => { await telegram("disconnect"); await drawDevices(); }), "bb-button");
  const notify = node("input", "bb-switch");
  notify.type = "checkbox";
  notify.setAttribute("role", "switch");
  notify.setAttribute("aria-label", tr("Сообщать, когда агент закончил"));
  notify.addEventListener("change", () => attempt(notify, () => telegram(notify.checked ? "notify" : "quiet")));
  host.append(bot);
  let botShown = "";
  function drawBot() {
    bot.hidden = !state.on;
    const {stage, bot: name, owner, link, qr, error} = state.telegram, now = JSON.stringify(state.telegram);
    // Поле с токеном не трогаем, пока в нём пишут.
    if (now === botShown) return;
    botShown = now;
    notify.checked = state.telegram.notify;
    const rows = [], fault = error && node("p", "phone-fault", trCore(error));
    if (!name || stage === "refused") {
      const line = node("div", "phone-address");
      line.append(token, plug);
      rows.push(bbRow(tr("Открывать Mecode в Telegram"), tr("Создайте бота у @BotFather командой /newbot и вставьте сюда его токен. Кнопка в боте откроет это же окно, а сам он напишет, когда агент закончит."), line));
    } else if (owner) {
      rows.push(bbRow(`@${name}`, tr`Подключён: ${owner}. Откройте бота и нажмите «Mecode» слева от поля ввода.`, unplug),
        bbRow(tr("Сообщать, когда агент закончил"), tr("Когда вы отошли от окна Mecode на компьютере. В сообщении только название чата, сама переписка в Telegram не уходит."), notify));
    } else {
      const actions = node("div", "phone-address is-end");
      actions.append(renew, unplug);
      rows.push(bbRow(`@${name}`, link ? tr("Откройте бота по этому коду и нажмите «Запустить». Бот будет слушать только вас.") : tr("Ссылка устарела. Возьмите новую."), actions));
      if (link) { const code = node("div", "phone-pairing"); code.append(qrCanvas(qr, tr("QR-код бота")), node("code", "phone-link", link)); rows.push(code); }
    }
    botBody.replaceChildren(...[...rows, fault].filter(Boolean));
  }

  host.append(bbCard(tr("Привязанные телефоны"), devices));
  host.append(bbCard(tr("Что важно знать"),
    bbRow(tr("Кто видит тексты"), tr("Соединение зашифровано, но проходит через серверы Cloudflare: технически он может его прочитать."), null),
    bbRow(tr("Чего с телефона сделать нельзя"), tr("Открыть терминал, поставить программы и плагины, увидеть ключи, войти в новый аккаунт и привязать другой телефон."), null),
    bbRow(tr("На экран «Домой»"), tr("Откройте меню браузера и выберите «На экран „Домой“»: Mecode будет открываться как приложение."), null)));
  const own = node("div");
  renderRemoteSettings(own);
  host.append(own);

  let shown = "";
  async function drawDevices() {
    const list = (await request("/api/devices")).devices.filter(device => !device.revoked && device.access === "full");
    // Время входа меняется всё время, а строка под рукой у человека прыгать не должна.
    const now = list.map(device => device.id).join() || "-";
    if (now === shown) return list.length;
    shown = now;
    const rows = list.map(device => {
      const drop = settingsButton(tr("Отвязать"), () => attempt(drop, async () => {
        await request(`/api/devices/${encodeURIComponent(device.id)}`, "DELETE");
        await drawDevices();
      }), "bb-button");
      drop.setAttribute("aria-label", tr`Отвязать ${device.name}`);
      return bbRow(device.name, device.last_seen_at ? tr`Последний вход: ${new Date(device.last_seen_at * 1000).toLocaleString(uiLocale)}` : tr("Ещё не заходил"), drop);
    });
    devices.replaceChildren(...(rows.length ? rows : [bbRow(tr("Телефонов нет"), tr("Привязанный телефон заходит без кода, пока вы его не отвяжете."), null)]));
    return list.length;
  }
  function draw() {
    drawBot();
    toggle.checked = state.on;
    status.hidden = !state.on;
    const [title, note] = status.querySelectorAll("strong, small").length > 1 ? status.querySelectorAll("strong, small") : [status.querySelector("strong"), status.firstElementChild.appendChild(node("small"))];
    writeText(title, state.stage === "on" ? state.url : state.stage === "missing" ? tr("Нет программы cloudflared") : state.stage === "publishing" ? tr("Адрес почти готов") : tr("Соединяемся"));
    writeText(note, state.loading == null ? [phoneStages[state.stage], state.error && trCore(state.error)].filter(Boolean).join(" ") : tr`Скачано ${state.loading} %`);
    install.remove();
    connect.remove();
    if (state.stage === "missing") status.append(install);
    if (state.stage === "on") status.append(connect);
    if (state.stage !== "on" || !state.on) code = null;
    pairing.hidden = !code;
    if (!code) return pairing.replaceChildren();
    const text = node("div"), left = node("small");
    left.dataset.left = "";
    text.append(node("strong", "", tr("Наведите камеру телефона")), node("small", "", tr("Или откройте адрес в браузере телефона и введите код:")), node("code", "phone-code", code.code), left);
    pairing.replaceChildren(qrCanvas(code.qr), text);
    tick();
  }
  function tick() {
    const left = pairing.querySelector("[data-left]"), seconds = code ? Math.ceil((code.until - Date.now()) / 1000) : 0;
    if (code && seconds <= 0) { code = null; return draw(); }
    if (left) writeText(left, tr`Код действует ещё ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`);
  }

  draw();
  let paired = await drawDevices();
  // Состояние меняется само: адрес приходит через несколько секунд, а телефон привязывается, пока открыта эта страница.
  timer = setInterval(async () => {
    if (!page.isConnected) return clearInterval(timer);
    tick();
    if (toggle.disabled || Date.now() % 2000 > 1000) return;
    try {
      const next = await settingInvoke("phone_status");
      if (JSON.stringify(next) !== JSON.stringify(state)) { state = next; draw(); }
      const count = await drawDevices();
      if (code && count > paired) { code = null; draw(); }
      paired = count;
    } catch { /* повторим через секунду */ }
  }, 1000);
}
