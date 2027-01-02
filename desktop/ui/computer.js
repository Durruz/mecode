"use strict";
// Управление компьютером: переключатель в чате, вопрос о программе и страница настроек.
// Разрешения, запреты и «Стоп» держит ядро (hub/computer.rs), здесь только показ и нажатия.
const computerControl = {
  state: {ready: false, version: "", codex: false, holder: null, ask: null},
  // Включено на новом экране: чата ещё нет, поэтому настройка ждёт его.
  fresh: false,
};
const computerPath = "M3 5h18v11H3zM9 20h6M12 16v4M8.500 8.500l3 2.500-3 2.500M13.500 13.500h3";

function computerGlyph() {
  const svg = inspectorGlyph("check");
  svg.firstElementChild.setAttribute("d", computerPath);
  return svg;
}
const computerOn = id => id ? Boolean(rooms.get(id)?.computer) : computerControl.fresh;

async function loadComputer() {
  try { applyComputer(await request("/api/computer")); }
  catch { /* старый сервер: переключатель останется, а ядро ответит словами */ }
}
function applyComputer(state) {
  const old = computerControl.state.ask?.id;
  computerControl.state = state;
  if (state.ask && state.ask.id !== old) void announceComputerAsk(state.ask);
  renderControls();
  document.dispatchEvent(new CustomEvent("computer-change"));
}

// Codex на компьютере с его приложением управляет сам, остальным нужен драйвер.
const computerUsable = agent => computerControl.state.ready || (agent === "codex" && computerControl.state.codex);

async function toggleComputer(place = mainPlace) {
  const {id} = place;
  if ((!id && place !== mainPlace) || sending.has(id)) return;
  const on = !computerOn(id);
  closeComposerPopover();
  if (on && !computerUsable(place.agent)) return openSettings("computer");
  if (!id) computerControl.fresh = on;
  else try { await request(roomPath(id, "/computer"), "PUT", {on}); }
  catch (error) { showChatError(id, error); }
  renderControls();
  if (place.id === id) place.input.focus();
}
// Первое сообщение создаёт чат: агент должен получить управление уже в нём.
async function adoptComputer(id) {
  if (!computerControl.fresh) return;
  computerControl.fresh = false;
  await request(roomPath(id, "/computer"), "PUT", {on: true});
}

function paintComputerToggle(place = mainPlace) {
  const {id, computerChip: chip} = place;
  const on = computerOn(id), busy = sending.has(id), holder = computerControl.state.holder;
  if (place === (toolsPlace() || mainPlace)) {
    $("toggle-computer").setAttribute("aria-pressed", String(on));
    $("toggle-computer").disabled = busy;
  }
  chip.disabled = busy;
  chip.hidden = !on;
  const program = holder?.room_id === id ? holder.program : "";
  writeText(chip.firstElementChild, program ? tr`Компьютер · ${program}` : tr("Компьютер"));
  chip.title = tr("Агент может управлять программами. Нажмите, чтобы выключить.");
}

// Вопрос стоит над полем ввода того чата, где работает агент. В других местах показана ссылка туда.
function renderComputerAsk(place) {
  const ask = computerControl.state.ask, here = ask && ask.room_id === place.id;
  let bar = place.form.parentElement.querySelector(":scope > .computer-ask");
  if (!ask || (!here && place !== mainPlace) || (!here && paneFor(ask.room_id))) return bar?.remove();
  const key = `${ask.id}/${here}`;
  if (bar?.dataset.key === key) return;
  const card = node("section", "computer-ask"), text = node("div"), name = names[ask.agent] || ask.agent;
  card.dataset.key = key;
  card.setAttribute("role", "alertdialog");
  card.setAttribute("aria-label", tr("Разрешение на управление программой"));
  text.append(node("strong", "", ask.text ? tr`${name} спрашивает о компьютере` : tr`${name} хочет управлять программой «${ask.title}»`),
    node("p", "", ask.text || tr`Агент увидит её окна, сможет нажимать кнопки и печатать. Файл: ${ask.file}`));
  const buttons = node("div", "computer-answers");
  const reply = (label, answer, style) => settingsButton(label, async () => {
    for (const button of buttons.children) button.disabled = true;
    try { applyComputer(await request("/api/computer/answer", "POST", {id: ask.id, answer})); }
    catch (error) {
      showChatError(place.id, error);
      await loadComputer();
      for (const button of buttons.children) button.disabled = false;
    }
  }, style);
  if (here) {
    buttons.append(reply(tr("Разрешить"), "yes", "computer-yes"));
    if (ask.always) buttons.append(reply(tr("Разрешать всегда"), "always", "computer-other"));
    buttons.append(reply(tr("Не разрешать"), "no", "computer-other"));
  } else buttons.append(settingsButton(tr("Открыть чат"), () => selectRoom(ask.room_id), "computer-yes"));
  card.append(computerGlyph(), text, buttons);
  if (bar) bar.replaceWith(card); else place.form.before(card);
}

// Агент ждёт ответа: если окно не впереди, сообщает Windows.
async function announceComputerAsk(ask) {
  if (settingsPreferences.notifyLevel === "off" || (document.hasFocus() && !document.hidden)) return;
  const body = ask.text || tr`${names[ask.agent] || ask.agent} хочет управлять программой «${ask.title}»`;
  try { await settingInvoke("show_windows_notification", {title: rooms.get(ask.room_id)?.title || "Mecode", body, roomId: ask.room_id}); }
  catch { /* уведомление не критично: карточка ждёт в чате */ }
}

async function renderComputerSettings(page) {
  const [config, state] = await Promise.all([request("/api/settings"), request("/api/computer")]);
  computerControl.state = state;
  const again = () => { page.replaceChildren(); return renderComputerSettings(page); };
  const act = (button, busy, work) => async () => {
    const label = button.textContent;
    button.disabled = true;
    button.textContent = busy;
    try { await work(); showError("settings-error", null); await loadComputer(); await again(); }
    catch (error) { showError("settings-error", error); button.disabled = false; button.textContent = label; }
  };
  const install = node("button", "bb-button", state.ready ? tr("Удалить") : tr("Установить"));
  install.type = "button";
  install.addEventListener("click", state.ready
    ? act(install, tr("Удаляем…"), () => settingInvoke("computer_remove"))
    : act(install, tr("Скачиваем…"), () => settingInvoke("computer_install")));
  page.append(bbCard(tr("Программа agent-desktop"),
    bbRow(state.ready ? tr`Установлена · версия ${state.version}` : tr("Не установлена"),
      state.ready ? tr("Включите в чате: «+» → «Управлять компьютером».") : tr`Читает окна и нажимает кнопки по просьбе агента. Открытый код, лицензия Apache 2.0, несколько мегабайт с GitHub. Mecode проверит контрольную сумму файла. Версия ${state.version}.`, install),
    bbRow("Codex", state.codex ? tr("У Codex своё управление из приложения Codex. Mecode показывает его вопросы и кнопку «Стоп».")
      : tr("Приложения Codex с включённым управлением здесь нет, поэтому Codex работает через ту же программу."), null)));

  const hands = node("input", "bb-switch");
  hands.type = "checkbox";
  hands.checked = config.computer.hands;
  hands.setAttribute("role", "switch");
  hands.setAttribute("aria-label", tr("Брать мышь и клавиатуру"));
  hands.addEventListener("change", async () => {
    hands.disabled = true;
    try { await saveCoreSettings({computer: {hands: hands.checked}}); }
    catch (error) { hands.checked = !hands.checked; showError("settings-error", error); }
    finally { hands.disabled = false; }
  });
  page.append(bbCard(tr("Как работает"),
    bbRow(tr("Брать мышь и клавиатуру"), tr("Сначала агент нажимает в фоне, не мешая вам. Если программа так не умеет, её окно выйдет вперёд, когда вы сделаете паузу. Без этого часть программ недоступна."), hands),
    bbRow(tr("Один чат за раз"), tr("Пока компьютером управляет один агент, другие ждут. Поверх окон висит полоса с кнопкой «Стоп»."), null)));

  const allowed = Object.entries(config.computer.allowed);
  const rows = allowed.map(([key, name]) => {
    const drop = node("button", "bb-button", tr("Забыть"));
    drop.type = "button";
    drop.setAttribute("aria-label", tr`Больше не разрешать «${name}» без вопроса`);
    drop.addEventListener("click", act(drop, tr("Удаляем…"), () => saveCoreSettings({computer: {allowed: {[key]: null}}})));
    return bbRow(name, key, drop);
  });
  page.append(bbCard(tr("Разрешены всегда"), ...(rows.length ? rows : [bbRow(tr("Пока ничего"), tr("О каждой новой программе агент спросит в чате."), null)])));
  page.append(bbCard(tr("Закрыто всегда"),
    bbRow(tr("Банки, платежи и биржи"), tr("Программы и страницы в браузере. Агент не видит их содержимое."), null),
    bbRow(tr("Пароли"), tr("Менеджеры паролей закрыты. Поле пароля, кода или номера карты агент видит пустым и заполнить не может."), null),
    bbRow(tr("Администратор, терминалы, другие агенты"), tr("Окна администратора, безопасность Windows, командная строка, Mecode, Claude и ChatGPT."), null)));
}
