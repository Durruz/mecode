"use strict";
// Настройки → Телефон: то же окно Mecode в браузере телефона. Вход, адрес и список команд держит приложение (phone.rs).
const phoneStages = {
  starting: tr("Получаем адрес. Обычно это несколько секунд."), missing: tr("Нужна бесплатная программа cloudflared: она соединяет телефон с этим компьютером. Mecode скачает её со страницы Cloudflare на GitHub, это около 50 МБ."),
  failed: tr("Адрес не получен. Mecode пробует снова."), on: tr("Готово, можно подключать телефон.")
};

function qrCanvas(rows) {
  const size = Math.max(3, Math.floor(232 / (rows.length + 8))), canvas = node("canvas", "phone-qr"), side = (rows.length + 8) * size;
  canvas.width = canvas.height = side;
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", tr("QR-код для входа с телефона"));
  const draw = canvas.getContext("2d");
  draw.fillStyle = "#fff";
  draw.fillRect(0, 0, side, side);
  draw.fillStyle = "#111";
  rows.forEach((row, y) => row.forEach((dark, x) => { if (dark) draw.fillRect((x + 4) * size, (y + 4) * size, size, size); }));
  return canvas;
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

  host.append(bbCard(tr("Привязанные телефоны"), devices));
  host.append(bbCard(tr("Что важно знать"),
    bbRow(tr("Кто видит тексты"), tr("Соединение зашифровано, но проходит через серверы Cloudflare: технически он может его прочитать."), null),
    bbRow(tr("Чего с телефона сделать нельзя"), tr("Открыть терминал, поставить программы и плагины, увидеть ключи, войти в новый аккаунт и привязать другой телефон."), null),
    bbRow(tr("На экран «Домой»"), tr("Откройте меню браузера и выберите «На экран „Домой“»: Mecode будет открываться как приложение."), null)));
  const own = node("div");
  renderRemoteSettings(own);
  host.append(own);

  async function drawDevices() {
    const list = (await request("/api/devices")).devices.filter(device => !device.revoked && device.access === "full");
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
    toggle.checked = state.on;
    status.hidden = !state.on;
    const [title, note] = status.querySelectorAll("strong, small").length > 1 ? status.querySelectorAll("strong, small") : [status.querySelector("strong"), status.firstElementChild.appendChild(node("small"))];
    writeText(title, state.stage === "on" ? state.url : state.stage === "missing" ? tr("Нет программы cloudflared") : tr("Соединяемся"));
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
      if (!code) return;
      const count = await drawDevices();
      if (count > paired) { code = null; draw(); }
      paired = count;
    } catch { /* повторим через секунду */ }
  }, 1000);
}
