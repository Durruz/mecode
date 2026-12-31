"use strict";
// Запись прогона: панель внизу доски. Ядро (hub/replay.rs) говорит, кто когда работал, что кому передал и где на ленте это место,
// а здесь лента, перемотка и подсветка окон.
window.canvasReplay = (() => {
  const speeds = [1, 2, 4], states = {ok: "done", failed: "failed", interrupted: "failed", canceled: "stopped", running: "now"};
  let panel = null, board = null, runs = [], run = null, at = 0, playing = false, speed = 1, frame = 0, seen = -1, chosen = -1;
  const parts = {};

  const glyph = d => { const svg = inspectorGlyph("check"); svg.firstElementChild.setAttribute("d", d); return svg; };
  const paths = {play: "M8 5v14l11-7z", pause: "M8 5v14M16 5v14", back: "M17 6l-8 6 8 6zM6 6v12", next: "M7 6l8 6-8 6zM18 6v12"};
  const nameOf = lane => lane.title === "Новый чат" ? tr("Новый чат") : lane.title; // i18n: слово ядра
  const clockOf = time => new Date(time).toLocaleTimeString(uiLocale, {hour: "2-digit", minute: "2-digit"});
  // Места, на которых останавливаются «Шаг вперёд» и «Шаг назад».
  const marks = () => [...new Set([0, ...run.turns.flatMap(turn => [turn.x, turn.end]), ...run.passes.map(pass => pass.x), 1])].sort((a, b) => a - b);
  const turnAt = x => run.turns.findLastIndex(turn => turn.x <= x + 1e-9 && (x < turn.end || turn.end >= 1));

  function build() {
    panel = node("section", "replay");
    panel.id = "canvas-replay";
    panel.setAttribute("aria-label", tr("Запись прогона"));
    const head = node("header"), tools = node("div", "replay-tools"), button = (key, label, icon, act, cls = "") => {
      const b = settingsButton(icon ? "" : label, act, "replay-button " + cls);
      if (icon) { b.append(glyph(paths[icon])); b.title = label; b.setAttribute("aria-label", label); }
      return parts[key] = b;
    };
    parts.pick = node("select", "bb-select");
    parts.pick.setAttribute("aria-label", tr("Какой прогон показать"));
    parts.pick.addEventListener("change", () => show(runs[parts.pick.selectedIndex]));
    parts.spent = node("span", "replay-spent");
    head.append(node("strong", "", tr("Запись прогона")), parts.pick, parts.spent, closeButton(close));
    parts.note = node("div", "replay-note");
    parts.note.setAttribute("role", "status");
    parts.lanes = node("div", "replay-lanes");
    parts.seek = node("input");
    Object.assign(parts.seek, {type: "range", min: 0, max: 1000, step: 1});
    parts.seek.className = "replay-seek";
    parts.seek.setAttribute("aria-label", tr("Место в записи"));
    parts.seek.addEventListener("input", () => { pause(); go(parts.seek.valueAsNumber / 1000); });
    tools.append(button("back", tr("Шаг назад"), "back", () => step(-1)), button("play", tr("Смотреть"), "play", toggle, "is-main"), button("next", tr("Шаг вперёд"), "next", () => step(1)),
      button("speed", "", "", () => { speed = speeds[(speeds.indexOf(speed) + 1) % speeds.length]; paintSpeed(); }), node("i"),
      button("broken", tr("Где сломалось"), "", () => { pause(); chosen = run.broken; go(run.turns[run.broken].end - 1e-6); }),
      button("repeat", tr("Повторить отсюда"), "", repeat));
    panel.append(head, parts.note, parts.lanes, tools);
    panel.addEventListener("keydown", event => {
      if (event.target.matches("select, input") && event.key !== "Escape") return;
      const act = {Escape: close, ArrowLeft: () => step(-1), ArrowRight: () => step(1), " ": toggle}[event.key];
      if (!act || event.key === " " && event.target.closest("button")) return;
      event.preventDefault();
      event.stopPropagation();
      act();
    });
    // Колесо и щелчки внутри панели к холсту не относятся.
    for (const type of ["wheel", "pointerdown", "dblclick", "contextmenu"]) panel.addEventListener(type, event => event.stopPropagation());
  }
  function paintSpeed() {
    parts.speed.textContent = tr`Скорость ×${speed}`;
  }
  function draw() {
    const rows = run.lanes.map((lane, i) => {
      const row = node("div", "replay-lane"), name = settingsButton(nameOf(lane), () => board.look(lane.key), "replay-name"), track = node("div", "replay-track");
      name.title = tr`Показать окно «${nameOf(lane)}»`;
      run.turns.forEach((turn, k) => {
        if (turn.lane !== i) return;
        const bar = settingsButton("", () => { pause(); chosen = k; go(turn.x); }, "replay-bar");
        bar.dataset.turn = k;
        bar.dataset.state = states[turn.status];
        bar.style.left = turn.x * 100 + "%";
        bar.style.width = Math.max(.6, (turn.end - turn.x) * 100) + "%";
        bar.title = [names[turn.agent] || turn.agent, turn.until ? modeDuration(Math.round((Date.parse(turn.until) - Date.parse(turn.from)) / 1000)) : tr("ещё работает"), modeSpent(turn.tokens, turn.estimated)].filter(Boolean).join(" · ");
        bar.setAttribute("aria-label", `${nameOf(lane)}: ${bar.title}`);
        track.append(bar);
      });
      for (const pass of run.passes) {
        if (pass.from !== i && pass.to !== i) continue;
        const dot = node("i", pass.to === i ? "replay-got" : "replay-gave");
        dot.dataset.role = pass.role || "wire";
        dot.style.left = pass.x * 100 + "%";
        track.append(dot);
      }
      row.append(name, track);
      return row;
    });
    parts.head = node("i", "replay-head");
    const ruler = node("div", "replay-lane is-ruler"), track = node("div", "replay-track");
    track.append(parts.seek, parts.head);
    ruler.append(node("span"), track);
    parts.lanes.replaceChildren(...rows, ruler);
    parts.broken.disabled = run.broken == null;
    parts.broken.title = run.broken == null ? tr("В этом прогоне ничего не сломалось") : tr`Остановилось на «${nameOf(run.lanes[run.turns[run.broken].lane])}»`;
    parts.spent.textContent = [modeSpent(run.tokens, run.estimated), modeDuration(Math.round(run.seconds))].filter(Boolean).join(" · ");
  }
  function describe() {
    const turn = run.turns[chosen >= 0 ? chosen : turnAt(at)], pass = run.passes.findLast(pass => pass.x <= at + 1e-9), title = node("p"), text = node("p", "replay-words");
    // Последнее, что случилось к этому месту: передача или работа. Выбранный ход важнее.
    if (chosen < 0 && pass && (!turn || pass.x >= turn.x - 1e-6)) {
      const names = [pass.from, pass.to].map(i => nameOf(run.lanes[i]));
      title.append(node("strong", "", pass.from === pass.to ? tr`${names[0]}: проверка вернула работу` : `${names[0]} → ${names[1]}`), node("time", "", clockOf(pass.at)));
      text.textContent = canvasPlain(pass.text);
    } else if (turn) {
      title.append(node("strong", "", nameOf(run.lanes[turn.lane])), node("span", "", names[turn.agent] || turn.agent), node("time", "", `${clockOf(turn.from)}${turn.until ? "–" + clockOf(turn.until) : ""}`), node("span", "", modeSpent(turn.tokens, turn.estimated)));
      text.textContent = turn.error ? trCore(turn.error) : canvasPlain(turn.words) || (turn.until ? tr("Ответа нет") : tr("Ещё работает"));
      text.classList.toggle("is-error", Boolean(turn.error));
    }
    parts.note.replaceChildren(title, text);
    const place = chosen >= 0 ? chosen : turnAt(at);
    parts.repeat.disabled = place < 0 || !run.turns[place].until;
    for (const bar of parts.lanes.querySelectorAll(".replay-bar")) bar.classList.toggle("is-chosen", Number(bar.dataset.turn) === place);
  }
  function go(x) {
    const before = at;
    at = Math.min(1, Math.max(0, x));
    if (chosen >= 0 && (at < run.turns[chosen].x - 1e-6 || at > run.turns[chosen].end + 1e-6)) chosen = -1;
    parts.seek.value = Math.round(at * 1000);
    parts.head.style.left = at * 100 + "%";
    const working = new Set(run.turns.filter(turn => turn.x <= at + 1e-9 && at < turn.end - 1e-9).map(turn => run.lanes[turn.lane].key));
    board.light(working);
    // Свет по проводу бежит вперёд вместе с записью. При перемотке назад передачи не повторяются.
    if (at > before) for (const pass of run.passes) if (pass.x > before && pass.x <= at + 1e-9 && at - before < .2) board.pulse([{from: run.lanes[pass.from].key, to: run.lanes[pass.to].key}]);
    describe();
  }
  function step(way) {
    pause();
    chosen = -1;
    const list = marks(), next = way > 0 ? list.find(mark => mark > at + 1e-6) : list.findLast(mark => mark < at - 1e-6);
    if (next !== undefined) go(next);
  }
  function pause() { playing = false; cancelAnimationFrame(frame); paintPlay(); }
  function paintPlay() {
    const label = playing ? tr("Пауза") : tr("Смотреть");
    parts.play.replaceChildren(glyph(paths[playing ? "pause" : "play"]), node("span", "", label));
    parts.play.title = label;
    parts.play.setAttribute("aria-label", label);
  }
  function toggle() {
    if (playing) return pause();
    if (at >= 1) go(0);
    playing = true;
    chosen = -1;
    paintPlay();
    // Короткий прогон не пролетает мимо глаз, длинный не тянется: от 8 до 40 секунд.
    const long = Math.min(40, Math.max(8, run.seconds / 12)) * 1000;
    let last = performance.now();
    const tick = now => {
      if (!playing) return;
      go(at + (now - last) / long * speed);
      last = now;
      if (at >= 1) return pause();
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
  }
  async function repeat() {
    const turn = run.turns[chosen >= 0 ? chosen : turnAt(at)];
    if (!turn) return;
    pause();
    const room = rooms.get(turn.room), member = room?.team_task && teamMember(room), title = nameOf(run.lanes[turn.lane]);
    const text = room?.team_task ? tr("Этот шаг и всё после него команда сделает заново. То, что она написала позже, в новую попытку не попадёт.")
      : tr("Чат получит то же сообщение ещё раз и ответит заново. Дальше работа пойдёт по проводам. Правки в файлах останутся, отменить их можно на карточке изменений.");
    if (!await confirmChatAction(tr`Повторить с «${title}»?`, text, tr("Повторить"))) return;
    try {
      if (room?.team_task) {
        if (!member) throw Error(tr("Этого шага в команде больше нет: его заменила следующая попытка."));
        await teamChange(member.run, "rewind", member.index);
        await teamResume(teamRun(member.run.id));
      } else await request(`/api/runs/${encodeURIComponent(turn.run)}/repeat`, "POST");
      close();
    } catch (error) { board.toast(errorText(error)); }
  }
  function show(next) {
    pause();
    run = next;
    chosen = -1;
    at = 0;
    draw();
    board.frame(run.lanes.map(lane => lane.key), panel.offsetHeight + 16);
    // Открывается на месте поломки, а если всё прошло хорошо, то с начала.
    if (run.broken != null) { chosen = run.broken; go(run.turns[run.broken].end - 1e-6); } else go(0);
  }
  async function open(owner) {
    board = owner;
    if (panel?.isConnected) return close();
    runs = await request("/api/replays");
    if (!runs.length) return board.toast(tr("Записывать пока нечего. Запись появится, когда один чат передаст работу другому."));
    if (!panel) { build(); paintSpeed(); }
    parts.pick.replaceChildren(...runs.map(item => new Option(`${nameOf({title: item.title})} · ${new Date(item.turns[0].from).toLocaleString(uiLocale, {day: "numeric", month: "short", hour: "2-digit", minute: "2-digit"})}`)));
    board.host.append(panel);
    board.host.toggleAttribute("data-replay", true);
    show(runs[0]);
    parts.play.focus({preventScroll: true});
  }
  function close() {
    if (!panel?.isConnected) return;
    pause();
    panel.remove();
    board.light(new Set());
    board.host.removeAttribute("data-replay");
    board.host.focus({preventScroll: true});
  }
  return {open, close, isOpen: () => Boolean(panel?.isConnected)};
})();
