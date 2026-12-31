"use strict";
// Предел сервиса в минуту. Считает и ждёт ядро (crates/mecode-core/src/pace.rs), FreeHand ведёт тот же счётчик сам.
// Здесь поля в карточке подключения, выбор вместо долгого ожидания и предупреждение перед «Командой».

// Предел первого уровня по документации сервиса. У Modular он на всю организацию, на все ключи и модели.
const knownPaces = [{host: /(^|\.)modular\.com$/, name: "Modular", requests: 60, tokens: 600000}];
const paceKey = (id, profile) => profile?.pace?.group || id;
const paceHost = url => { try { return new URL(url).hostname; } catch { return ""; } };
const paceCount = n => new Intl.NumberFormat(uiLocale).format(n);
function paceText({requests, tokens}) {
  return [requests && `${paceCount(requests)} ${tr.count(requests, "запрос|запроса|запросов")}`, tokens && `${paceCount(tokens)} ${tr.count(tokens, "токен|токена|токенов")}`].filter(Boolean).join(tr(" и ")) + tr(" в минуту");
}
// Предел общего счётчика — самый строгий среди его подключений: так же считает ядро.
function paceOf(key, profiles) {
  const own = Object.entries(profiles).filter(([id, profile]) => !profile.archived && paceKey(id, profile) === key).map(([, profile]) => profile.pace || {});
  const strictest = name => Math.min(...own.map(pace => pace[name] || Infinity));
  return Object.fromEntries(["requests", "tokens"].map(name => [name, Number.isFinite(strictest(name)) ? strictest(name) : 0]));
}
// Кто ещё идёт в тот же счётчик.
function paceMates(id, profiles) {
  return Object.entries(profiles).filter(([other, profile]) => other !== id && !profile.archived && paceKey(other, profile) === paceKey(id, profiles[id])).map(([, profile]) => profile.name);
}
function paceSummary(id, profiles) {
  const limit = paceOf(paceKey(id, profiles[id]), profiles), mates = paceMates(id, profiles);
  if (!limit.requests && !limit.tokens) return "";
  return tr`До ${paceText(limit)}` + (mates.length ? tr`, общий лимит с «${mates.join("», «")}»` : "");
}

// ---- Карточка подключения ----
function paceFields(id, profiles, url) {
  const saved = profiles[id]?.pace || {}, box = node("details", "cx-pace"), pair = node("div", "cx-pair"), more = node("div", "cx-pair");
  const known = node("p", "cx-note"), twin = node("p", "cx-note");
  const number = (label, value, max) => {
    const input = node("input", "bb-input");
    Object.assign(input, {type: "number", min: 0, max, step: 1, value: value || "", autocomplete: "off"});
    input.setAttribute("aria-label", label);
    pair.append(settingsField(label, input));
    return input;
  };
  const select = (label, options, value) => {
    const input = settingsSelect(options, value);
    input.className = "bb-input";
    input.setAttribute("aria-label", label);
    more.append(settingsField(label, input));
    return input;
  };
  const requests = number(tr("Запросов в минуту"), saved.requests, 1000000), tokens = number(tr("Токенов в минуту"), saved.tokens, 1e12);
  const groups = new Map(), others = Object.entries(profiles).filter(([other, profile]) => other !== id && (profile.chat_api || profile.claude_api));
  for (const [other, profile] of others) {
    const key = paceKey(other, profile);
    if (key !== id) groups.set(key, [...(groups.get(key) || []), profile.name]);
  }
  if (saved.group && !groups.has(saved.group)) groups.set(saved.group, [tr("удалённое подключение")]);
  const group = select(tr("Чей это лимит"), [["", tr("Только этого подключения")], ...[...groups].map(([key, list]) => [key, tr`Общий с «${list.join("», «")}»`])], saved.group || "");
  const spare = select(tr("Если ждать дольше минуты"), [["", tr("Спросить меня")], ...modeAgents().filter(agent => agent !== id).map(agent => [agent, tr`Перейти на «${names[agent] || agent}»`])], saved.spare || "");
  const paint = () => {
    const host = paceHost(url()), found = knownPaces.find(item => item.host.test(host)), shared = group.value ? paceOf(group.value, profiles) : {};
    requests.placeholder = shared.requests ? tr`${paceCount(shared.requests)}, как у общего` : tr("Без предела");
    tokens.placeholder = shared.tokens ? tr`${paceCount(shared.tokens)}, как у общего` : tr("Без предела");
    known.replaceChildren();
    if (found && !group.value && !requests.value && !tokens.value) known.append(tr`У ${found.name} на первом уровне ${paceText(found)} на всю организацию.` + " ",
      settingsButton(tr("Подставить"), () => { [requests.value, tokens.value] = [found.requests, found.tokens]; paint(); }, "cx-link"));
    // Второй ключ той же организации запас не прибавляет.
    const mate = host && !group.value && others.find(([other, profile]) => !profile.archived && paceKey(other, profile) !== id && paceHost((profile.chat_api || profile.claude_api).base_url) === host);
    twin.replaceChildren();
    if (mate && !["localhost", "127.0.0.1", "[::1]"].includes(host)) twin.append(tr`Адрес тот же, что у «${mate[1].name}». Если ключи одной организации, лимит у них один.` + " ",
      settingsButton(tr("Считать вместе"), () => { group.value = paceKey(...mate); paint(); }, "cx-link"));
    for (const line of [known, twin]) line.hidden = !line.childNodes.length;
  };
  for (const input of [requests, tokens, group]) input.addEventListener("input", paint);
  box.append(node("summary", "", tr("Лимиты в минуту")), pair, known, more, twin,
    node("p", "cx-note", tr("Ближе к пределу запросы встают в очередь: агент ждёт и не падает. Счёт один на все чаты, доску и «Команду». Токены из кэша не считаются.")));
  box.open = Boolean(saved.requests || saved.tokens || saved.group || saved.spare);
  paint();
  return {node: box, paint, open: () => { box.open = true; },
    valid: () => [requests, tokens].every(input => { if (!input.checkValidity()) box.open = true; return input.reportValidity(); }),
    // Ничего не выбрано: предела нет, в настройках о нём ничего не остаётся.
    value: () => requests.value || tokens.value || group.value || spare.value
      ? {requests: Number(requests.value) || 0, tokens: Number(tokens.value) || 0, group: group.value, spare: spare.value || null} : null};
}
async function savePace(id, value, before) {
  const plain = pace => JSON.stringify(pace ? [pace.requests || 0, pace.tokens || 0, pace.group || "", pace.spare || null] : null);
  if (plain(value) !== plain(before)) await saveCoreSettings({acp_profiles: {entries: {[id]: {pace: value}}}});
}
// У подключения Anthropic своя карточка настройки, лимиты сохраняются отдельно.
function paceCard(id, profiles, saved) {
  const card = node("section", "cx-card"), box = node("div", "cx-fields"), row = node("div", "cx-submit");
  const fields = paceFields(id, profiles, () => profiles[id].claude_api.base_url);
  fields.open();
  const save = settingsButton(tr("Сохранить лимиты"), async () => {
    if (!fields.valid()) return;
    save.disabled = true;
    try { await savePace(id, fields.value(), profiles[id].pace); await loadAcpProfiles(); await saved(); }
    catch (error) { showError("settings-error", error); save.disabled = false; }
  }, "send");
  row.append(save);
  box.append(fields.node, node("p", "cx-note", tr("С полным доступом запросы отправляет сам Claude Code. Он ждёт лимит по-своему, в этот счёт его запросы не входят.")), row);
  card.append(box);
  return card;
}

// ---- Долгое ожидание ----
// Агент ждёт сам. Если ждать дольше минуты или сервис снова отказал, предлагаем не ждать: задание и правки остаются.
const paceQuiet = new Map(); // чат/агент -> ход, для которого выбрали «Подождать»
let paceSwap = null; // {id, agent, model, effort}: чем заменить ждущего
function paceStuck(roomId, agent) {
  const entry = rooms.get(roomId)?.busy?.includes(agent) ? turnEntry(roomId, agent) : null;
  return entry?.stuck && paceQuiet.get(roomId + "/" + agent) !== entry.start ? entry : null;
}
function paceReason(agent, entry) {
  const name = names[agent] || agent;
  return entry.stuck > 1 ? [tr("Сервис снова отказал: слишком много запросов."), tr`${name} подождёт и попробует ещё раз.`] : [tr("Ждать дольше минуты: лимит сервиса занят."), tr`${name} стоит в очереди и продолжит работу.`];
}
// Другая модель того же подключения и другие подключения. С тем же лимитом они ждали бы так же.
function paceOptions(room, agent, allowed = () => true) {
  const key = providerInfo.get(agent)?.limit?.key, current = composerAgentSettings(room, agent)?.model || "";
  const models = modelEntries(agent, room?.id).map(entry => entry.id).filter(id => id !== current);
  const agents = modeAgents().filter(id => id !== agent && allowed(id) && !(key && providerInfo.get(id)?.limit?.key === key));
  return {model: models[0], agent: agents[0]};
}
// Кнопки одни и те же в чате и на карточке «Команды».
function paceButtons(roomId, room, agent, {id, allowed, repaint}) {
  const {model, agent: other} = paceOptions(room, agent, allowed), entry = turnEntry(roomId, agent);
  const pick = (next, model) => () => { paceSwap = {id, agent: next, model: model || "", effort: ""}; repaint(); };
  return [{id: "wait", label: tr("Подождать"), run: () => { paceQuiet.set(roomId + "/" + agent, entry?.start); repaint(); }},
    model !== undefined && {id: "model", label: tr("Другая модель"), run: pick(agent, model)},
    other && {id: "agent", label: tr("Другое подключение"), main: true, run: pick(other, modelEntries(other, room?.id)[0]?.id)}].filter(Boolean);
}
// Прежний агент останавливается, работу продолжает выбранный. Сменилась только модель — продолжает он же.
async function paceMove(roomId, from, {agent, model, effort}) {
  const settings = composerAgentSettings(rooms.get(roomId), agent);
  if (settings && (settings.model !== model || (settings.effort || "") !== effort)) await persistAgent(roomId, agent, {...settings, model, effort, fast: false});
  await request(roomPath(roomId, `/agents/${from}/stop`), "POST");
  if (agent !== from) return handOver(roomId, from, agent);
  await request(roomPath(roomId, "/messages"), "POST", {text: tr`@${providerInfo.get(agent)?.alias || agent} Продолжай с того места, на котором остановился.`});
}
function renderPaceOffer(place) {
  const room = rooms.get(place.id), bar = place.form.parentElement?.querySelector(":scope > .pace-offer");
  // Идущий режим и круг на доске держат своего агента: там он ждёт до конца.
  const held = !room || room.workflow || room.cycle?.state === "active" || Object.values(modes).some(mode => !mode.apart && mode.holds?.(room));
  const agent = held ? null : room.busy?.find(id => paceStuck(room.id, id));
  if (!agent) return bar?.remove();
  const id = room.id + "/" + agent, entry = turnEntry(room.id, agent), swap = paceSwap?.id === id ? paceSwap : null;
  const shape = JSON.stringify([id, entry.start, entry.stuck > 1, swap]);
  if (bar?.dataset.key === shape) return;
  const next = node("div", "auto-offer pace-offer"), text = node("p"), [what, then] = paceReason(agent, entry);
  next.dataset.key = shape;
  next.setAttribute("role", "status");
  const run = action => async () => {
    for (const control of next.querySelectorAll("button, select")) control.disabled = true;
    try { await action(); } catch (error) { showChatError(room.id, error); }
    for (const control of next.querySelectorAll("button, select")) control.disabled = false;
  };
  const button = ({label, main, run: action}) => settingsButton(label, run(action), main ? "auto-take" : "auto-change");
  if (swap) {
    const form = node("div", "team-swap");
    form.append(...swapFields(room, swap, modeAgents(), values => { paceSwap = {...swap, ...values}; renderControls(); }));
    next.append(form, button({label: tr("Продолжить так"), main: true, run: async () => { await paceMove(room.id, agent, swap); paceSwap = null; renderControls(); }}),
      button({label: tr("Отмена"), run: () => { paceSwap = null; renderControls(); }}));
  } else {
    text.append(node("strong", "", what), " " + then + " " + tr("Задание и готовые правки сохранятся."));
    next.append(text, ...paceButtons(room.id, room, agent, {id, repaint: renderControls}).map(button));
  }
  if (bar) bar.replaceWith(next); else place.form.before(next);
}

// ---- «Команда» ----
// Исполнители, чьи запросы идут в один счётчик. Состав подбирает главный — одному подключению он может дать и несколько частей.
function sharedPace(workers, crew = false) {
  const groups = new Map();
  for (const agent of workers) {
    const limit = providerInfo.get(agent)?.limit;
    if (limit) groups.set(limit.key, {limit, agents: [...(groups.get(limit.key)?.agents || []), agent]});
  }
  return [...groups.values()].find(({agents}) => agents.length > 1 || crew && workers.length === 1) || null;
}
function paceGap({workers, crew, in_turn}, choose) {
  const shared = !in_turn && sharedPace(workers, Boolean(crew));
  return shared ? {text: tr`У исполнителей один лимит на всех (${teamNames(shared.agents)}): ${paceText(shared.limit)}. Одновременно они будут чаще ждать.`,
    label: tr("Запускать по очереди"), run: () => choose({in_turn: true})} : null;
}
function paceOrder({workers, crew, in_turn}, choose) {
  if (!in_turn && !sharedPace(workers, Boolean(crew))) return [];
  return [modeLimit("order", tr("Как исполнители делают свои части"), [["", tr("Части одновременно")], ["turn", tr("Части по очереди")]], in_turn ? "turn" : "", value => choose({in_turn: value === "turn"}))];
}
