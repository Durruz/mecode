"use strict";
// P1: «План → Изменения → Проверка» для конкретного запуска.
// План берётся из ответа в режиме плана, изменения — из Git и diff,
// проверка — из журнала запусков. Решение и замечания хранятся локально.

const runReviewState = new Map();
const reviewDrafts = new Map();
const reviewFolds = new Map();

function reviewSection(key, icon, label, badge, defaultOpen) {
  const box = node('details','review-section');
  box.open = reviewFolds.get(key) ?? defaultOpen;
  box.addEventListener('toggle', () => { if (box.isConnected) reviewFolds.set(key,box.open); });
  const head = node('summary');
  head.append(inspectorGlyph(icon),node('strong','',label),node('span','review-section-meta',badge));
  box.append(head);
  return box;
}

function reviewHash(text) {
  let hash = 2166136261;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return `${text.length}-${(hash >>> 0).toString(16)}`;
}

function reviewPlanSteps(text) {
  const lines = String(text || "").split(/\r?\n/);
  const numbered = [];
  for (const line of lines) {
    const match = line.match(/^\s*(?:\d+[.)]|[-*•])\s+(.+)$/);
    if (match) numbered.push(match[1].replace(/\*\*/g, "").trim());
  }
  if (numbered.length) return numbered.slice(0, 20);
  return String(text || "")
    .split(/\n\s*\n/)
    .map((part) => part.trim())
    .filter(Boolean)
    .slice(0, 12);
}

function reviewIsVerification(text) {
  return /(провер|тест|test|build|сборк|lint|typecheck|проверить)/i.test(text);
}

function reviewRunStatus(run) {
  if (!run) return tr("Запусков ещё не было");
  if (run.status === "running") return tr("Выполняется");
  if (run.status === "ok") return tr("Успешно");
  if (run.status === "failed") return tr("Ошибка");
  if (run.status === "canceled") return tr("Отменён");
  return tr("Прерван");
}

function reviewDecisionLabel(decision) {
  if (decision === "accepted") return tr("Принято");
  if (decision === "changes_requested") return tr("Запрошены правки");
  return tr("Решение не сохранено");
}

async function reviewLoad(room) {
  const runs = await request(roomPath(room.id, "/runs?limit=5")).catch(() => []);
  const runId = Array.isArray(runs) && runs[0]?.id ? runs[0].id : null;
  const [record, git] = await Promise.all([
    settingInvoke("run_review_get", { roomId: room.id, runId }),
    settingInvoke("workspace_git_status", { roomId: room.id }).catch(() => null)
  ]);
  return { runs: Array.isArray(runs) ? runs : [], record, git };
}

function reviewPlanMessage(room) {
  if (historyPages.has(room.id)) return historyPages.get(room.id).plan;
  const messages = [...(history.get(room.id)?.values() || [])]
    .filter((message) => message.kind === "chat")
    .sort((left, right) => left.seq - right.seq);
  const planPrompt = [...messages].reverse().find((message) => message.plan && message.author === "user");
  if (!planPrompt) return null;
  return messages.find((message) => message.seq > planPrompt.seq && message.author !== "user") || null;
}

function reviewNoteLine(target) {
  const match = String(target || "").match(/^file:(.*):(\d+)$/);
  return match ? { path: match[1], line: Number(match[2]) } : null;
}

function reviewAddNote(record, target, text, planVersion, diffVersion) {
  const value = String(text || "").trim();
  if (!value) return false;
  record.notes.push({
    id: crypto.randomUUID(),
    target,
    text: value.slice(0, 4000),
    plan_version: planVersion,
    diff_version: diffVersion,
    created_at: new Date().toISOString(),
    resolved: false
  });
  return true;
}

async function reviewSave(room, record, status) {
  try {
    const saved = await settingInvoke("run_review_save", { record });
    runReviewState.set(room.id, saved);
    status.textContent = tr("Сохранено локально. Ветка не отправлена, PR не создан.");
    return saved;
  } catch (error) {
    status.textContent = errorText(error);
    return null;
  }
}

async function renderRunReview(content, room) {
  if (panel !== "review" || (room && room.id !== toolRoom())) return;
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", tr("Выберите чат.")));
    return;
  }
  if (content.firstElementChild?.dataset?.room === room.id && content.querySelector('.run-review textarea:focus, .run-review select:focus')) return;
  const loading = node("p", "empty-panel", tr("Загружаем запуск…"));
  content.replaceChildren(loading);
  const currentRequest = () => panel === "review" && room.id === toolRoom() && loading.parentNode === content;
  let data;
  try {
    data = await reviewLoad(room);
  } catch (error) {
    if (currentRequest()) content.replaceChildren(node("p", "empty-panel", errorText(error)));
    return;
  }
  if (!currentRequest()) return;

  const run = data.runs[0] || null;
  const planMessage = reviewPlanMessage(room);
  const planText = planMessage?.text || "";
  const steps = reviewPlanSteps(planText);
  const planVersion = steps.length ? reviewHash(`${planMessage.seq}:${planText}`) : "no-plan";
  const changes = data.git?.repository ? (data.git.changes || []) : [];
  const diffVersion = reviewHash(`${run?.id || "no-run"}:${changes.map((change) => `${change.path}:${change.status}`).join("|")}`);
  const record = data.record || {
    room_id: room.id,
    run_id: run?.id || "",
    plan_version: planVersion,
    diff_version: diffVersion,
    notes: [],
    updated_at: new Date().toISOString()
  };
  if (record.run_id !== (run?.id || "") && record.notes.length) {
    // Решение относится к прошлому запуску, но не удаляется молча.
    record.stale_run = record.run_id;
  }
  if (record.plan_version !== planVersion || record.diff_version !== diffVersion) {
    // Версии показываются у каждого замечания; запись не переписывается.
    record.stale_versions = true;
  }
  record.run_id = run?.id || record.run_id;
  record.plan_version = planVersion;
  record.diff_version = diffVersion;
  runReviewState.set(room.id, record);

  const page = node("div", "run-review");
  page.dataset.room = room.id;
  const key = `${room.id}:${run?.id || "local"}`;
  const status = node("p", "run-review-status");
  status.setAttribute("role", "status");
  const overview = node("section", "ins-card review-overview");
  const header = node("div", "run-review-header");
  const summary = node("strong", "", run ? tr`Запуск ${run.id.slice(0,8)}` : tr("Обзор задачи"));
  const decision = node("span", "review-decision");
  function syncDecision() {
    decision.dataset.value = record.decision || "none";
    decision.textContent = record.decision ? reviewDecisionLabel(record.decision) : tr("Без решения");
  }
  syncDecision();
  header.append(summary,decision);
  overview.append(header);
  if (data.git?.branch) overview.append(node("small", "review-branch", tr`Ветка · ${data.git.branch}`));
  page.append(overview);
  const planCard = reviewSection(`${key}:plan`, "plan", tr("План"), steps.length ? String(steps.length) : tr("Не создан"), !!steps.length);
  if (!steps.length) {
    planCard.append(node("p", "empty-panel", planMessage ? tr("В ответе нет шагов плана.") : tr("Включите режим «План» в чате и отправьте задачу.")));
  } else {
    const list = node("ol", "run-review-plan");
    steps.forEach((step, index) => {
      const item = node("li", reviewIsVerification(step) ? "verification" : "");
      const top = node("div", "run-review-step");
      top.append(node("span", "run-review-step-text", step));
      const statusText = run?.status === "failed" && index === steps.length - 1 ? tr("ошибка") : run?.status === "ok" ? tr("выполнено") : run?.status === "running" ? tr("в работе") : tr("ожидает");
      top.append(node("span", "run-review-step-status", statusText));
      item.append(top);
      item.append(node("small", "run-review-hint", reviewIsVerification(step) ? tr("Шаг проверки") : ""));
      list.append(item);
    });
    planCard.append(list);
  }
  overview.append(planCard);

  const changesCard = reviewSection(`${key}:files`, "changes", tr("Изменения"), !data.git ? tr("Нет данных") : !data.git.repository ? tr("Вне Git") : changes.length ? String(changes.length) : tr("Нет"), !!changes.length);
  const diffBox = node("div", "run-review-diff");
  if (!data.git) {
    changesCard.append(node("p", "empty-panel", tr("Git недоступен: изменения нельзя показать.")));
  } else if (!data.git.repository) {
    changesCard.append(node("p", "empty-panel", data.git.message || tr("Папка чата не является Git-репозиторием.")));
  } else if (!changes.length) {
    changesCard.append(node("p", "empty-panel", tr("В рабочей папке нет изменений.")));
  } else {
    const list = node("div", "run-review-files");
    for (const change of changes) {
      const row = node("div", "run-review-file");
      const open = node("button", "run-review-file-button", change.path);
      open.append(node("span", "change-kind", gitChangeName(change.status)));
      open.type = "button";
      open.addEventListener("click", () => void reviewOpenDiff(room.id, change.path, diffBox, record, planVersion, diffVersion, status));
      const note = settingsButton(tr("Замечание"), () => {
        reviewFocusNote(record, `file:${change.path}`, planVersion, diffVersion, status);
      }, "bb-button");
      row.append(open, note);
      list.append(row);
    }
    changesCard.append(list);
  }
  changesCard.append(diffBox);
  overview.append(changesCard);

  const checkCard = reviewSection(`${key}:check`, "check", tr("Проверки"), run ? reviewRunStatus(run) : tr("Не запускались"), run?.status === "failed");
  checkCard.dataset.status = run?.status || "idle";
  if (!run) {
    checkCard.append(node("p", "empty-panel", tr("Запусков ещё не было.")));
  } else {
    const meta = node("ul", "settings-list");
    meta.append(node("li", "", tr`Статус: ${reviewRunStatus(run)}`));
    if (run.duration_ms != null) meta.append(node("li", "", tr`Длительность: ${(run.duration_ms / 1000).toFixed(1)} с`));
    if (run.error) meta.append(node("li", "run-review-error", tr`Ошибка: ${trCore(run.error)}`));
    checkCard.append(meta);
    const activities = (run.activities || []).filter(Boolean);
    if (activities.length) {
      const list = node("ul", "settings-list run-review-checks");
      for (const line of activities) {
        const check = /(test|build|cargo|npm|pytest|lint|сборк|провер)/i.test(line);
        list.append(node("li", check ? "check" : "", line));
      }
      checkCard.append(list);
    } else {
      checkCard.append(node("p", "empty-panel", tr("Команды проверки не записаны.")));
    }
  }
  overview.append(checkCard);

  const notesCard = node("section", "ins-card review-compose");
  const noteHead = inspectorHeading("note",tr("Замечания"));
  noteHead.append(node("span","ins-count",String(record.notes.length)));
  notesCard.append(noteHead);
  const noteTarget = node("select", "bb-select");
  noteTarget.setAttribute("aria-label", tr("К чему относится замечание"));
  addOption(noteTarget,"overall",tr("Общий итог"));
  for (const [index, step] of steps.entries()) addOption(noteTarget, `step:${index + 1}`, tr`Шаг ${index + 1}: ${step.slice(0, 80)}`);
  for (const change of changes) addOption(noteTarget, `file:${change.path}`, tr`Файл: ${change.path}`);

  const noteText = node("textarea", "bb-input run-review-note-text");
  noteText.rows = 3;
  noteText.placeholder = tr("Что исправить или уточнить?");
  noteText.setAttribute("aria-label", tr("Текст замечания"));
  const draft = reviewDrafts.get(room.id);
  if (draft) {
    noteText.value = draft.text;
    if (![...noteTarget.options].some(o => o.value===draft.target)) addOption(noteTarget,draft.target,draft.target);
    noteTarget.value = draft.target;
  }
  const addNote = settingsButton(tr("Добавить замечание"), async () => {
    const next = {...record,notes:[...record.notes]};
    if (!reviewAddNote(next, noteTarget.value, noteText.value, planVersion, diffVersion)) return;
    addNote.disabled = true;
    if (await reviewSave(room, next, status)) {
      reviewDrafts.delete(room.id);
      noteText.value = "";
      if (page.isConnected) await renderRunReview(content,room);
    } else { addNote.disabled = false; }
  }, "bb-button");
  function keepNote() {
    addNote.disabled = !noteText.value.trim();
    if (!noteText.value) reviewDrafts.delete(room.id);
    else reviewDrafts.set(room.id,{text:noteText.value,target:noteTarget.value});
  }
  noteText.addEventListener('input',keepNote);
  noteTarget.addEventListener('change',keepNote);
  keepNote();
  notesCard.append(noteTarget, noteText, addNote);

  const noteList = node("div", "run-review-notes");
  for (const note of record.notes) {
    const item = node("div", "run-review-note");
    const stale = note.plan_version !== planVersion || note.diff_version !== diffVersion;
    item.append(node("strong", "", [...noteTarget.options].find(o=>o.value===note.target)?.textContent || note.target));
    item.append(node("p", "", note.text));
    if (stale) {
      item.append(node("small", "run-review-stale", tr`Замечание к версии плана ${note.plan_version}, изменений ${note.diff_version}. Текущая версия отличается.`));
    }
    const remove = settingsButton(tr("Удалить"), async () => {
      const next = {...record,notes:record.notes.filter(item=>item.id!==note.id)};
      if (await reviewSave(room, next, status)) await renderRunReview(content, room);
    }, "bb-button");
    item.append(remove);
    noteList.append(item);
  }
  notesCard.append(noteList);
  page.append(notesCard);

  const actions = node("div", "run-review-actions");
  async function decide(value) {
    if (value === "changes_requested" && !record.notes.length) {
      status.textContent = tr("Сначала добавьте замечание.");
      noteText.focus(); return;
    }
    if (await reviewSave(room, {...record,decision:value}, status)) {
      record.decision = value;
      syncDecision();
      cancel.hidden = false;
      status.textContent = value === "accepted" ? tr("Принято локально. Публикации в Git нет.") : tr("Решение сохранено. Агент не запускается автоматически.");
    }
  }
  const accept = settingsButton(tr("Принять"), () => decide("accepted"), "bb-button ins-primary");
  accept.prepend(inspectorGlyph("accept"));
  const request = settingsButton(tr("На доработку"), () => decide("changes_requested"), "bb-button");
  request.title=tr("Запросить правки");
  const cancel = settingsButton(tr("Сбросить проверку"), async () => {
    if (!await confirmChatAction(tr("Сбросить проверку?"), tr("Будут удалены решение и все замечания к этому запуску. Файлы останутся без изменений."), tr("Сбросить"))) return;
    try {
      await settingInvoke("run_review_clear", { roomId: room.id, runId: record.run_id || null });
      runReviewState.delete(room.id);
      await renderRunReview(content, room);
    } catch (error) {status.textContent = errorText(error);}
  }, "bb-button review-reset");
  cancel.hidden = !record.decision && !record.notes.length;
  actions.append(accept, request, cancel);
  page.append(actions,status);
  content.replaceChildren(page);
}

function reviewFocusNote(record, target, planVersion, diffVersion, status) {
  const section = document.querySelector(".run-review");
  const select = section?.querySelector("select");
  if (!select) return;
  if (![...select.options].some((option) => option.value === target)) addOption(select, target, target);
  select.value = target;
  select.dispatchEvent(new Event("change"));
  section.querySelector("textarea")?.focus();
  if (status) status.textContent = tr`Цель замечания: ${target}`;
}

async function reviewOpenDiff(roomId, path, box, record, planVersion, diffVersion, status) {
  box.replaceChildren(node("p", "empty-panel", tr("Загружаем diff…")));
  try {
    const diff = await settingInvoke("workspace_git_diff", { roomId, path });
    box.replaceChildren();
    const header = node("div", "run-review-diff-header");
    header.append(node("strong", "", path));
    const note = settingsButton(tr("Замечание к файлу"), () => reviewFocusNote(record, `file:${path}`, planVersion, diffVersion, status), "bb-button");
    header.append(note);
    box.append(header);
    if (diff.message) box.append(node("p", "empty-panel", diff.message));
    const patch = [diff.staged, diff.unstaged].filter(Boolean).join("\n");
    if (!patch) {
      box.append(node("p", "empty-panel", diff.binary ? tr("Двоичный файл") : diff.untracked ? tr("Новый файл без текстового diff") : tr("Текстовых изменений нет.")));
      return;
    }
    let lineNumber = 0;
    for (const raw of patch.split(/\r?\n/)) {
      const row = node("div", raw.startsWith("+") && !raw.startsWith("+++") ? "diff-line add" : raw.startsWith("-") && !raw.startsWith("---") ? "diff-line remove" : "diff-line");
      if (!raw.startsWith("@@") && !raw.startsWith("\\")) lineNumber += 1;
      const number = node("span", "diff-line-number", raw.startsWith("@@") ? "" : String(lineNumber));
      const text = node("code", "", raw || " ");
      const mark = node("button", "diff-note", "↳");
      mark.type = "button";
      mark.title = tr("Замечание к этой строке");
      const selectedLine = lineNumber;
      mark.addEventListener("click", () => reviewFocusNote(record, `file:${path}:${selectedLine}`, planVersion, diffVersion, status));
      row.append(number, text, mark);
      box.append(row);
    }
    if (diff.truncated) box.append(node("p", "empty-panel", tr("Diff показан частично.")));
  } catch (error) {
    box.replaceChildren(node("p", "empty-panel", errorText(error)));
  }
}

function initializeRunReviewUi() {
  const button = document.getElementById("open-run-review");
  if (!button) return;
  button.addEventListener("click", () => {
    const open = document.getElementById("inspector-toggle")?.getAttribute("aria-expanded") === "true";
    if (open && panel === "review") {
      setPanelVisibility(document.getElementById("inspector"), false, button);
    } else {
      setPanelVisibility(document.getElementById("inspector"), true, button);
      selectPanel("review");
    }
  });
}

initializeRunReviewUi();
