"use strict";

// Чат в окне доски. Это та же панель, что «второй чат»: своя лента, поле ввода, модель, доступ и «Стоп».
// Отличие одно: она лежит на холсте и засыпает, когда её не видно.
class CanvasChat extends SplitChat {
  static count = 0;
  constructor(host, owner) {
    const suffix = "-canvas-" + ++CanvasChat.count;
    const root = SplitChat.template.cloneNode(true);
    for (const element of [root, ...root.querySelectorAll("[id]")]) {
      element.dataset.part = element.id;
      element.id += suffix;
    }
    root.hidden = false;
    // Элементы панели ищутся по id, поэтому сначала она встаёт на страницу.
    host.append(root);
    super(root, suffix);
    this.owner = owner;
    this.turn = node("div", "cw-turn");
    this.turn.hidden = true;
    this.root.querySelector(".composer-area").before(this.turn);
  }

  async open(id) {
    this.id = id;
    const title = rooms.get(id)?.title || "";
    this.input.setAttribute("aria-label", tr`Сообщение в чат «${title}»`);
    this.feed.setAttribute("aria-label", tr`История чата «${title}»`);
    this.el("split-send").setAttribute("aria-label", tr("Отправить"));
    this.input.placeholder = tr("Напишите сообщение");
    this.input.value = drafts.get(id) || "";
    this.renderControls();
    this.paintTurn();
    // Mecode мог запуститься сразу с доской: главного чата, который загружает список моделей, ещё не было.
    if (connected) void loadModels().catch(() => {});
    await this.load();
  }

  // Меню режима лежит поверх холста: внутри окна его обрезал бы край.
  get panels() { return $("canvas-view"); }
  // Кто отвечает в обычном чате, говорит список получателей рядом.
  get plainMode() { return tr("Режим"); }

  // Место в сетке чатов и выпадающий список окну доски не нужны.
  setVisible() {}
  updateRooms() {}
  updateToggle() {}
  // Так окно Mecode сообщает, что чата больше нет.
  close() { this.owner.forget(this.id); }
  // Непрочитанным чат остаётся, если его окно за краем экрана или видно только карточкой.
  get inSight() { return this.owner.sees(this.id); }

  sleep() {
    this.reset();
    this.root.remove();
  }

  // Ширина ленты сейчас сменится, и строки перенесутся заново. Вверху остаётся то, что человек читал.
  hold() {
    if (this.nearBottom()) return () => this.toEnd();
    const view = this.scroll, top = () => view.getBoundingClientRect().top;
    const row = [...this.feed.children].find(el => el.getBoundingClientRect().bottom > top() + 1);
    if (!row) return () => {};
    const box = row.getBoundingClientRect(), share = (top() - box.top) / box.height;
    return () => {
      const now = row.getBoundingClientRect(), scale = view.getBoundingClientRect().height / view.offsetHeight || 1;
      view.scrollTop += (now.top + share * now.height - top()) / scale;
    };
  }

  renderHistory(bottom) {
    super.renderHistory(bottom);
    if (!this.feed.childElementCount) this.feed.append(this.owner.blank(this.id));
  }

  append(message) {
    this.feed.querySelector(".cw-blank")?.remove();
    super.append(message);
  }

  // Чем агент занят прямо сейчас: строка над полем ввода.
  paintTurn() {
    const room = rooms.get(this.id);
    this.paintModes();
    const working = room && connected ? [...new Set([...room.busy, ...(room.queued || [])])].filter(agent => !Object.values(modes).some(mode => mode.covers?.(room, room, agent))) : [];
    // «В очереди» не объясняет, почему молчит чат на конце провода с ожиданием.
    const waits = working.length ? this.owner.waits(this.id) : "";
    this.turn.hidden = !working.length;
    while (this.turn.children.length > working.length) this.turn.lastElementChild.remove();
    working.forEach((agent, i) => {
      let row = this.turn.children[i];
      if (!row) {
        row = node("div", "cw-turn-row");
        row.append(node("span", "agent-spinner"), node("strong"), node("span", "cw-turn-text"), node("time"));
        row.firstElementChild.setAttribute("aria-hidden", "true");
        this.turn.append(row);
      }
      const state = liveTurn(room, agent), [, name, text, time] = row.children;
      const done = state.kind === "think" && lastStep(room, agent);
      const label = waits && !room.busy.includes(agent) ? waits : [state.label, state.context, done && tr`последний шаг: ${done}`].filter(Boolean).join(" · ");
      const values = [[name, names[agent] || agent], [text, label], [time, state.elapsed]];
      for (const [element, value] of values) if (element.textContent !== value) element.textContent = value;
      row.classList.toggle("is-stalled", Boolean(state.warn));
    });
  }
}

// Последние слова чата для карточки. Та же выжимка, что присылает ядро при открытии доски.
function canvasWord(message) {
  const {text, question} = splitAgentQuestion(message.text || "");
  const agent = !["user", "system"].includes(message.author);
  // Просьбы агентам пропускаем, из итогов режимов берём слова без данных карточки.
  const service = message.author === "system" && (message.kind === "pair" || message.kind === "persistent");
  const body = !service ? text.replace(/^.*MECODE_REVIEW:.*$\n?/gm, "") : /^<mecode_/.test(text) ? "" : text.replace(/\s*```mecode-[^]*$/, "");
  return {author: message.author, kind: message.kind, ts: message.ts, text: (question || body).trim().slice(0, 400),
    asks: agent && message.kind === "chat" && Boolean(question || /\?\s*$/.test(text))};
}

// На карточке разметка только мешает: остаются сами слова.
function canvasPlain(text) {
  return String(text || "").replace(/```[^]*?(?:```|$)/g, " ").replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*\*|__|`/g, "").replace(/^\s*(?:#{1,6}|>|[-*])\s+/gm, "").replace(/\s+/g, " ").trim();
}
// Крупный значок агента. Рисунок общий с панелью лимитов, а там у него свой размер.
function canvasFace(agent) {
  const face = avatar(agent), art = face.querySelector("svg"), logo = art && document.querySelector(art.querySelector("use").getAttribute("href"));
  if (logo) art.setAttribute("viewBox", `0 0 ${logo.width.baseVal.value} ${logo.height.baseVal.value}`);
  return face;
}

// Состояние чата одним словом. `rank` задаёт порядок столбцов в раскладке «По состоянию»: сначала то, что ждёт человека.
function canvasState(room, word) {
  // Команда закончила, но без человека её правки в проект не попадут, а соседи по проводам не начнут.
  if (room.teams?.some(team => team.ready)) return {key: "ask", rank: 0, label: tr("Ждут вас"), text: tr("Перенесите правки команды")};
  if (room.resume) return {key: "wait", rank: 2, label: tr("В работе"), text: tr`Лимит, продолжит ${resumeTime(room.resume.at)}`};
  const run = modeState(room);
  if (run) return run.asks ? {key: "ask", rank: 0, label: tr("Ждут вас"), text: run.title} : {key: "work", rank: 2, label: tr("В работе"), text: run.title};
  const agent = room.busy?.[0];
  if (agent) {
    const {label, elapsed} = liveTurn(room, agent);
    return {key: "work", rank: 2, label: tr("В работе"), text: [label, elapsed].filter(Boolean).join(" · "), step: lastStep(room, agent)};
  }
  if (room.queued?.length) return {key: "work", rank: 2, label: tr("В работе"), text: tr("В очереди")};
  if (!word) return {key: "empty", rank: 4, label: tr("Не начаты"), text: tr("Пустой чат")};
  if (word.kind === "error") return {key: "error", rank: 0, label: tr("Ждут вас"), text: tr("Ошибка")};
  if (word.author === "system" && /^Ход \(.+\) был прерван перезапуском Mecode\.$/.test(word.text)) // i18n: слова ядра
    return {key: "error", rank: 0, label: tr("Ждут вас"), text: tr("Прервано")};
  if (word.asks) return {key: "ask", rank: 0, label: tr("Ждут вас"), text: tr("Ждёт ответа")};
  if (roomIsUnread(room)) return {key: "fresh", rank: 1, label: tr("Новые ответы"), text: tr("Новый ответ")};
  return {key: "done", rank: 3, label: tr("Готово"), text: tr("Готово")};
}
