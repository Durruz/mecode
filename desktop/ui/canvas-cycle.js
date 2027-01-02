"use strict";
// Круг на доске: один чат делает, второй проверяет, замечания сами возвращаются первому.
// Порядок ведёт ядро (hub/cycle.rs), здесь подпись на проводе и настройка пределов.

const cycleDefaults = {rounds: 5, tokens: 1000000, minutes: 120, check: "", done_when: ""};
const cycleRounds = [1, 2, 3, 5, 8, 12, 20, 0], cycleMinutes = [30, 60, 120, 240, 480, 1440, 0];

/** Что написано над проводом. `run` — круг из чата исполнителя: идущий или последний. */
function cycleLabel(rules, run) {
  if (!run) return rules.rounds ? tr`По кругу, до ${`${rules.rounds} ${tr.count(rules.rounds, "проверки|проверок|проверок")}`}` : tr("По кругу");
  const {pair} = run, spent = modeSpent(pair.spent, run.estimated), round = Math.max(pair.round, 1);
  if (run.state === "active") {
    const who = agent => names[agent] || agent;
    const step = run.hold ? tr`ждёт вас: ${trCore(run.hold).replace(/\.$/, "")}` : run.testing ? tr("идёт проверка командой")
      : pair.stage === "reviewing" ? tr`${who(pair.reviewer)} проверяет` : pair.stage === "fixing" ? tr`${who(pair.doer)} исправляет` : tr`${who(pair.doer)} делает`;
    return [(run.rules?.rounds ?? rules.rounds) ? tr`Круг ${round} из ${pair.max_rounds}` : tr`Круг ${round}`, step, spent].filter(Boolean).join(" · ");
  }
  const count = `${round} ${tr.count(round, "круг|круга|кругов")}`;
  return [run.state === "stopped" ? tr("Круг остановлен") : pair.approved ? tr("Цель достигнута") : pair.reason ? trCore(pair.reason).split(". ")[0].replace(/\.$/, "") : tr("Круги кончились, замечания остались"), count, spent].filter(Boolean).join(" · ");
}
/** Кнопки идущего или остановленного круга. */
function cycleActions(run) {
  if (!run) return [];
  if (run.state === "active") return [...(run.hold ? ["resume"] : []), "stop"];
  return run.pair.findings?.some(item => item.state === "open") ? ["resume"] : [];
}
/** Почему этот провод не может стать кругом. Пусто — может. */
function cycleRefusal(wires, from, to, closesLoop) {
  const own = w => w.from === from && w.to === to || w.from === to && w.to === from;
  if (wires.some(w => w.cycle && !own(w) && [w.from, w.to].some(id => id === from || id === to))) return tr("Чат может быть только в одном круге. Сначала снимите другой.");
  const waits = cycleWaits(wires).filter(w => !own(w));
  if (closesLoop(waits, from, to) || closesLoop(waits, to, from)) return tr("Эти чаты ждут друг друга через другие окна. Сначала снимите там «Ждать ответа».");
  return "";
}
/** Кто кого ждёт. Чаты одного круга заканчивают вместе, поэтому для ожидания они связаны в обе стороны. */
function cycleWaits(wires) {
  return wires.flatMap(w => w.cycle ? [{from: w.from, to: w.to}, {from: w.to, to: w.from}] : w.wait ? [w] : []);
}
/** Пределы и цель в подсказке провода. `change` получает только то, что поменяли. */
function cycleForm(rules, change) {
  const box = node("div", "cycle-form"), limits = node("div", "mode-limits");
  const field = (key, label, hint, max) => {
    const row = node("label", "cycle-field"), input = node("input");
    input.type = "text";
    input.maxLength = max;
    input.value = rules[key] || "";
    input.placeholder = hint;
    input.spellcheck = false;
    input.dataset.key = key;
    input.addEventListener("change", () => change({[key]: input.value.trim()}));
    row.append(node("span", "", label), input);
    return row;
  };
  limits.append(
    modeLimit("rounds", tr("Сколько раз проверять"), cycleRounds.map(n => [n, n === 1 ? tr("Одна проверка") : n ? tr`До ${`${n} ${tr.count(n, "круга|кругов|кругов")}`}` : tr("Без предела кругов")]), rules.rounds, n => change({rounds: Number(n)})),
    modeBudget(rules.tokens, tokens => change({tokens})),
    modeLimit("minutes", tr("Сколько времени можно работать"), cycleMinutes.map(n => [n, n ? tr`До ${pilotTime(n)}` : tr("Без предела времени")]), rules.minutes, n => change({minutes: Number(n)})));
  const budgetNote = node("p", "cycle-budget-note", tr("Расход круга считается после первого ответа. Пределы проверяются между ходами."));
  box.append(field("done_when", tr("Цель достигнута, когда"), tr("например, все тесты проходят"), 1000), field("check", tr("Проверять командой"), tr("например, npm test"), 500), limits, budgetNote);
  return box;
}
