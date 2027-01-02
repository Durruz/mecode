"use strict";
// В общей ленте отвечают выбранные участники. Личная переписка открывается в отдельном чате.
// Узел живёт дольше снимка: поле ввода и прокрутка не сбиваются, когда приходит новое сообщение.
(function (global) {
  const tr = (text, ...values) => {
    if (typeof global.tr === "function") return global.tr(text, ...values);
    if (Array.isArray(text)) text = text.reduce((all, part, i) => all + (i ? "{" + (i - 1) + "}" : "") + part, "");
    return String(text).replace(/\{(\d+)\}/g, (hole, i) => i < values.length ? values[i] : hole);
  };
  const SILENT = 120000, LIMIT = 20000, MAX_RECIPIENTS = 20;
  const time = iso => { const value = Date.parse(iso || ""); return Number.isFinite(value) ? value : null; };
  function span(ms) {
    const s = Math.max(0, Math.round(ms / 1000));
    return s < 60 ? tr`${s} с` : s < 3600 ? tr`${Math.floor(s / 60)} мин ${s % 60} с` : tr`${Math.floor(s / 3600)} ч ${Math.floor(s % 3600 / 60)} мин`;
  }

  /** Кто может отвечать: местные агенты и подписанные на события Dot и Duet. Занят тот, от кого уже ждут ответа. */
  function members(locals, cloud, talk) {
    const busy = new Set(), last = new Map();
    for (const row of talk) {
      for (const to of row.to || []) if (to.state === "wait") busy.add(to.id);
      if (row.author !== "user") last.set(row.author, row.at);
    }
    const team = [...locals.map(a => ({...a, kind: "local", canReply: true})), ...cloud.map(a => ({id: a.id, name: a.name || a.id, label: a.label, job: a.job || "", kind: a.kind, look: a.look, canReply: Boolean(a.listens)}))]
      .map(a => ({...a, status: busy.has(a.id) ? "working" : "idle", lastReplyAt: last.get(a.id) || null}));
    global.shtabRoute?.labelDuplicates(team);
    return team;
  }
  const lastTalker = talk => { for (let i = talk.length - 1; i >= 0; i--) if (talk[i].author !== "user") return talk[i].author; return null; };

  // Состав показываем и отправляем по одним правилам. «Всем» включает и тех, кто ещё занят.
  function audience({team, talk, text, chosen, direct}) {
    if (direct) {
      const peer = team.find(a => a.id === direct);
      if (peer?.canReply) return {ids: [direct], why: "direct"};
      return peer ? {ids: [], why: "private", contact: direct} : {ids: [], why: "unavailable"};
    }
    if (chosen === "all") return {ids: team.filter(a => a.canReply).map(a => a.id), why: "all"};
    if (chosen) return team.some(a => a.id === chosen && a.canReply)
      ? {ids: [chosen], why: "hand"} : {ids: [], why: "unavailable"};
    const found = global.shtabRoute?.pick({text, agents: team, lastId: lastTalker(talk)});
    if (found?.why === "ambiguous") return {ids: [], why: found.why, choices: found.ids};
    if (found) return {ids: [found.id], why: found.why};
    const called = global.shtabRoute?.pick({text, agents: team.map(a => ({...a, canReply: true}))});
    return called?.why === "mention" ? {ids: [], why: "private", contact: called.id} : {ids: [], why: ""};
  }

  function createTalk(opts) {
    const doc = global.document;
    const el = (tag, name, text) => { const node = doc.createElement(tag); if (name) node.className = name; if (text != null) node.textContent = text; return node; };
    const button = (label, name, key, run) => {
      const node = el("button", "shtab-btn " + (name || "shtab-btn--ghost"), label);
      node.type = "button";
      if (key) node.setAttribute("data-shtab-key", key);
      node.addEventListener("click", async () => {
        node.disabled = true;
        try { await run(); } catch (error) { opts.error(error); }
        finally { if (node === send) paintWho(); else node.disabled = false; }
      });
      return node;
    };
    const root = el("div", "shtab-talk"), nav = el("nav", "shtab-talk-nav"), pane = el("div", "shtab-talk-pane");
    const header = el("header", "shtab-talk-header"), title = el("h3"), hint = el("span"), picker = el("select", "shtab-field shtab-talk-picker");
    const feed = el("div", "shtab-talk-feed"), who = el("div", "shtab-talk-who"), line = el("div", "shtab-talk-editor");
    nav.setAttribute("aria-label", tr("Диалоги"));
    picker.setAttribute("aria-label", tr("Выберите диалог"));
    picker.setAttribute("data-shtab-key", "talk-picker");
    picker.addEventListener("change", () => select(picker.value));
    header.append(title, picker, hint);
    feed.setAttribute("role", "log");
    let team = [], talk = [], chosen = null, direct = "", detached = false;
    let history = new Map(), navKey = "", whoKey = "";
    const named = id => { const agent = team.find(a => a.id === id); return agent?.label || agent?.name || opts.nameOf(id) || id; };
    const targets = () => audience({team, talk, text: current.input.value, chosen, direct});
    const reasons = {mention: tr("вы назвали по имени"), talk: tr("разговор с ним"), role: tr("подходит по роли"), turn: tr("дольше всех не отвечал"), hand: tr("вы выбрали")};

    // У каждого диалога своё поле, в том числе история отмены ввода и незавершённая отправка.
    const threads = new Map(), unseen = new Set();
    function thread(id) {
      if (!threads.has(id)) {
        const input = el("textarea", "shtab-field");
        input.rows = 2;
        input.setAttribute("data-shtab-key", "talk-input");
        input.addEventListener("input", () => {
          const bottom = atEnd();
          paintWho();
          if (bottom) feed.scrollTop = feed.scrollHeight;
        });
        input.addEventListener("keydown", event => {
          if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
            event.preventDefault();
            if (!send.disabled) send.click();
          }
        });
        threads.set(id, {input, sending: false, position: {end: true}});
      }
      return threads.get(id);
    }
    let current = thread(direct);
    function select(id) {
      if (direct === id) return;
      remember();
      direct = id;
      current = thread(id);
      unseen.delete(id);
      line.replaceChildren(current.input, send);
      redraw();
    }
    function face(agent) {
      const node = el("span", "shtab-who-face");
      node.setAttribute("aria-hidden", "true");
      global.shtabRooms?.applyCharacterArt(node, agent.kind, agent.id, agent.status, agent.look);
      return node;
    }
    function paintChats() {
      const label = direct ? tr`Лично · ${named(direct)}` : tr("Общий чат");
      const count = team.filter(a => a.canReply).length;
      const pickerIds = new Set([...team.map(a => a.id), ...history.keys(), ...threads.keys()]);
      pickerIds.delete("");
      const entries = Array.from(pickerIds, id => {
        const agent = team.find(a => a.id === id);
        return {id, label: named(id), off: !agent, external: agent && !agent.canReply, kind: agent?.kind, look: agent?.look};
      });
      const key = JSON.stringify([direct, entries, ...unseen]);
      if (key === navKey) return;
      navKey = key;
      title.textContent = label;
      hint.textContent = direct ? tr("Отдельная переписка") : tr("Сообщения видны всем");
      feed.setAttribute("aria-label", label);
      current.input.placeholder = direct ? tr`Сообщение для ${named(direct)}` : tr("Сообщение в общий чат. @имя выбирает, кто ответит");
      current.input.setAttribute("aria-label", current.input.placeholder);
      const focus = nav.contains(doc.activeElement) ? doc.activeElement.getAttribute("data-shtab-key") : null;
      const offset = nav.scrollTop;
      nav.replaceChildren();
      picker.replaceChildren();
      const contact = (id, name, detail, icon, parent) => {
        const node = el("button", "shtab-talk-contact"), copy = el("span", "shtab-talk-contact-text");
        node.type = "button";
        node.setAttribute("aria-pressed", String(direct === id));
        node.setAttribute("data-shtab-key", id ? "talk-direct-" + id : "talk-group");
        node.addEventListener("click", () => {
          select(id);
          current.input.focus({preventScroll: true});
        });
        node.title = name;
        copy.append(el("strong", "", name));
        if (detail) copy.append(el("small", "", detail));
        node.append(icon, copy);
        if (unseen.has(id)) node.append(el("small", "shtab-talk-badge", tr("Новое")));
        nav.append(node);
        const option = el("option", "", (id ? tr`Лично · ${name}` : name) + (unseen.has(id) ? " •" : ""));
        option.value = id;
        parent.append(option);
      };
      const group = el("span", "shtab-talk-group-icon");
      group.setAttribute("aria-hidden", "true");
      contact("", tr("Общий чат"), tr`На связи · ${count}`, group, picker);
      if (entries.length) {
        const personal = el("optgroup");
        personal.label = tr("Лично");
        picker.append(personal);
        nav.append(el("h4", "", tr("Лично")));
        for (const a of entries) {
          contact(a.id, a.label, a.off ? tr("Недоступен") : a.external ? tr("На сайте") : "", face(a), personal);
        }
      }
      picker.value = direct;
      nav.scrollTop = offset;
      if (focus) Array.from(nav.querySelectorAll("button")).find(n => n.getAttribute("data-shtab-key") === focus)?.focus();
    }
    function paintWho() {
      const now = targets(), input = current.input;
      const tooMany = now.ids.length > MAX_RECIPIENTS;
      send.disabled = current.sending || tooMany || !now.ids.length || !input.value.trim();
      // В личном диалоге адресат уже выбран. Для внешнего сайта нужна отдельная кнопка.
      who.hidden = now.why === "direct";
      send.hidden = Boolean(direct && now.contact);
      if (who.hidden) { whoKey = ""; who.replaceChildren(); return; }
      const key = JSON.stringify([navKey, now, chosen, Boolean(input.value.trim())]);
      if (key === whoKey) return;
      whoKey = key;
      const focus = who.contains(doc.activeElement) ? doc.activeElement.getAttribute("data-shtab-key") : null;
      const list = el("div", "shtab-talk-people");
      const note = el("span", "shtab-talk-next");
      note.setAttribute("role", "status");
      who.replaceChildren(list, note);
      const chip = (id, label, on, run, title) => {
        const node = el("button", "shtab-side-chip", label);
        node.type = "button"; node.title = title || ""; node.setAttribute("aria-pressed", String(on)); node.setAttribute("data-shtab-key", "talk-to-" + id);
        node.addEventListener("click", run);
        list.append(node);
        return node;
      };
      function choose(id) {
        const bottom = atEnd();
        chosen = id === chosen ? null : id;
        paintWho();
        if (bottom) feed.scrollTop = feed.scrollHeight;
        input.focus({preventScroll: true});
      }
      if (!direct && !now.choices) {
        chip("auto", tr("Авто"), !chosen, () => choose(null), tr("Ответит один участник"));
        chip("all", tr("Всем"), chosen === "all", () => choose("all"), tr("Ответят все участники на связи"));
      }
      if (!direct) for (const agent of team) {
        if (now.choices && !now.choices.includes(agent.id)) continue;
        if (agent.canReply) chip(agent.id, named(agent.id), chosen === agent.id, () => choose(agent.id), agent.job);
        else if (now.choices) chip(agent.id, tr`Скопировать и открыть ${named(agent.id)}`, false, () => privately(agent.id), tr("Не подписан на сообщения. Текст скопируется, сайт откроется рядом.")).classList.add("shtab-talk-private");
      }
      list.hidden = !list.children.length;
      if (now.contact) {
        note.textContent = tr`${named(now.contact)} пока только лично. Вставляете и отправляете вы сами.`;
        const label = input.value.trim() ? tr`Скопировать и открыть ${named(now.contact)}` : tr("Открыть сайт");
        who.append(button(label, "shtab-btn--primary", "talk-private", () => privately(now.contact)));
      } else if (now.choices) note.textContent = tr("Несколько совпадений. Выберите получателя по подписи.");
      else if (tooMany) note.textContent = tr`На связи больше ${MAX_RECIPIENTS} участников. Выберите одного.`;
      else if (now.why === "unavailable") note.textContent = tr("Получатель недоступен. Черновик останется здесь.");
      else if (!now.ids.length) note.textContent = team.some(a => a.canReply) ? tr("Никто не свободен. Выберите, кто ответит.") : tr("Отвечать пока некому.");
      else if (now.why === "all") note.textContent = tr`Ответят все: ${now.ids.length}` + " · " + now.ids.map(named).join(", ");
      else note.textContent = tr`Ответит ${named(now.ids[0])} · ${reasons[now.why]}`;
      if (focus) Array.from(who.querySelectorAll("[data-shtab-key]")).find(node => node.getAttribute("data-shtab-key") === focus)?.focus();
    }

    /** Mecode сам на сайтах не печатает: копируем текст и открываем личный чат. */
    async function privately(id) {
      const input = current.input, text = input.value.trim();
      if (text) {
        try { await global.navigator.clipboard.writeText(text); }
        catch {
          if (current.input === input) input.select();
          opts.error(new Error(tr("Не удалось скопировать. Выделите текст в поле ввода и нажмите Ctrl+C.")));
          return;
        }
      }
      try { await opts.openPrivate(id); } catch (error) { opts.error(error); }
    }
    const send = button(tr("Отправить"), "shtab-btn--primary", "talk-send", async () => {
      const source = current, peer = direct, choice = chosen, text = source.input.value.trim(), {ids} = targets();
      if (source.sending || !text || !ids.length || ids.length > MAX_RECIPIENTS) return;
      if (Array.from(text).length > LIMIT) throw new Error(tr`Сократите сообщение до ${LIMIT.toLocaleString()} знаков.`);
      source.sending = true;
      try {
        await opts.action({op: peer ? "direct" : "say", text, to: ids});
        if (source.input.value.trim() === text) {
          source.input.value = "";
          if (!peer && choice === chosen) chosen = null;
        }
        opts.changed();
      } finally { source.sending = false; }
    });
    line.append(current.input, send);
    const atEnd = () => feed.scrollHeight - feed.scrollTop - feed.clientHeight < 40;
    const unread = button(tr("Новые сообщения ↓"), "shtab-btn--primary shtab-talk-unread", "talk-unread", () => {
      feed.scrollTop = feed.scrollHeight;
      unread.hidden = true;
    });
    unread.hidden = true;
    feed.addEventListener("scroll", () => { if (atEnd()) unread.hidden = true; });
    pane.append(header, feed, unread, who, line);
    root.append(nav, pane);

    // Запоминаем видимую строку, а не только число пикселей: старые записи могут уйти из ленты.
    function remember() {
      if (!feed.clientHeight) return;
      const position = current.position = {end: atEnd(), top: feed.scrollTop, last: talk.at(-1)?.id, unread: !unread.hidden};
      if (position.end) return;
      const top = feed.getBoundingClientRect().top;
      const first = Array.from(feed.children).find(row => row.getBoundingClientRect().bottom > top);
      if (first) Object.assign(position, {id: first.dataset.id, offset: first.getBoundingClientRect().top - top});
    }

    function stateOf(row, to, now) {
      const start = time(to.at) ?? now, name = named(to.id);
      if (to.state === "moved") return tr`${name}: вопрос передан другому`;
      if (to.state === "error") return tr`${name}: не получилось. ${global.trCore ? global.trCore(to.error || "") : to.error || ""}`;
      if (to.state === "done") return tr`${name} ответил за ${span((time(to.done_at) ?? now) - start)}`;
      if (to.problem) return tr`${name}: событие не дошло (${to.problem}) · ждём ${span(now - start)}`;
      if (to.got_at) return tr`${name} прочитал через ${span(time(to.got_at) - start)} · ждём ${span(now - start)}`;
      if (to.told_at) return tr`${name}: событие доставлено · ждём ${span(now - start)}`;
      return tr`Ждём ответа: ${name} · ${span(now - start)}`;
    }
    function paintFeed() {
      const now = opts.now(), position = current.position;
      feed.replaceChildren();
      if (!talk.length) {
        const intro = el("div", "shtab-talk-empty"), faces = el("div");
        const people = team.filter(a => direct ? a.id === direct : a.canReply);
        for (const agent of people.slice(0, 3)) faces.append(face(agent));
        if (people.length) intro.append(faces);
        if (direct) intro.append(el("strong", "", named(direct)), el("p", "", tr("Сообщения здесь не попадут в общий чат.")));
        else intro.append(el("strong", "", tr("Спросите команду")), el("p", "", tr("Выберите «Всем» для ответа каждого или укажите одно имя через @.")));
        feed.append(intro);
      }
      for (const row of talk) {
        const mine = row.author === "user", item = el("article", "shtab-talk-row" + (mine ? " shtab-talk-row--mine" : ""));
        item.dataset.id = row.id;
        const name = el("strong", "shtab-talk-name", mine ? tr("Вы") : named(row.author));
        if (time(row.at) != null) {
          const date = new Date(row.at), stamp = el("time", "", date.toLocaleTimeString(doc.documentElement?.lang || undefined, {hour: "2-digit", minute: "2-digit"}));
          stamp.dateTime = row.at;
          stamp.title = date.toLocaleString(doc.documentElement?.lang || undefined);
          name.append(stamp);
        }
        item.append(name, el("p", "shtab-talk-text", row.text));
        for (const to of row.to || []) {
          item.append(el("small", "shtab-talk-state shtab-talk-state--" + to.state, stateOf(row, to, now)));
          if (direct || to.state !== "wait" || now - (time(to.at) ?? now) < SILENT) continue;
          // Молчит две минуты: предлагаем другого, но сами не переключаем.
          const other = global.shtabRoute?.pick({text: "", agents: team.filter(a => !(row.to || []).some(t => t.id === a.id)), lastId: null});
          item.append(other ? button(tr`Молчит. Спросить ${named(other.id)}`, "", "talk-move-" + row.id, () => opts.action({op: "talk_move", id: row.id, from: to.id, to: other.id})) : el("small", "shtab-talk-state", tr("Молчит, а других свободных нет.")));
        }
        feed.append(item);
      }
      if (position.end) {
        feed.scrollTop = feed.scrollHeight;
        unread.hidden = true;
      } else {
        const row = Array.from(feed.children).find(el => el.dataset.id === position.id);
        feed.scrollTop = row ? feed.scrollTop + row.getBoundingClientRect().top - feed.getBoundingClientRect().top - position.offset : position.top;
        unread.hidden = !position.unread && talk.at(-1)?.id === position.last;
      }
    }
    function redraw() {
      talk = history.get(direct) || [];
      paintChats();
      paintWho();
      paintFeed();
    }
    return {
      el: root,
      openDirect(id) { select(id); current.input.focus({preventScroll: true}); },
      remember() { remember(); detached = true; },
      update(snapshot) {
        if (!detached) remember();
        detached = false;
        const group = Array.isArray(snapshot.shared?.talk) ? snapshot.shared.talk : [];
        const next = new Map(Object.entries(snapshot.shared?.direct || {}).filter(([, rows]) => Array.isArray(rows)));
        next.set("", group);
        if (history.size) for (const [id, rows] of next) {
          const last = rows.at(-1);
          if (id !== direct && last && last.author !== "user" && last.id !== history.get(id)?.at(-1)?.id) unseen.add(id);
        }
        history = next;
        const jobs = new Map((snapshot.shared?.profiles || []).map(p => [p.id, p.job]));
        team = members(opts.locals(), snapshot.agents.filter(a => a.kind === "dot" || a.kind === "duet").map(a => ({...a, job: jobs.get(a.id)})), group);
        redraw();
      },
      get waits() { return talk.some(row => (row.to || []).some(to => to.state === "wait")); }
    };
  }
  global.shtabTalk = {createTalk, members, audience, lastTalker, span};
  if (typeof module !== "undefined" && module.exports) module.exports = global.shtabTalk;
})(typeof window !== "undefined" ? window : globalThis);
