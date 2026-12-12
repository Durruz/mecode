"use strict";
// P1: «План → Изменения → Проверка» для конкретного запуска.
// План берётся из ответа в режиме плана, изменения — из Git и diff,
// проверка — из журнала запусков. Решение и замечания хранятся локально.

const runReviewState = new Map();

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
  if (!run) return "Запусков ещё не было";
  if (run.status === "running") return "Выполняется";
  if (run.status === "ok") return "Успешно";
  if (run.status === "failed") return "Ошибка";
  if (run.status === "canceled") return "Отменён";
  return "Прерван";
}

function reviewDecisionLabel(decision) {
  if (decision === "accepted") return "Принято";
  if (decision === "changes_requested") return "Запрошены правки";
  return "Решение не сохранено";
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
    status.textContent = "Сохранено локально. Ветка не отправлена, PR не создан.";
    return saved;
  } catch (error) {
    status.textContent = error?.message || String(error);
    return null;
  }
}

async function renderRunReview(content, room) {
  if (panel !== "review" || (room && room.id !== activeId)) return;
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", "Выберите чат."));
    return;
  }
  const loading = node("p", "empty-panel", "Загружаем запуск…");
  content.replaceChildren(loading);
  const currentRequest = () => panel === "review" && room.id === activeId && loading.parentNode === content;
  let data;
  try {
    data = await reviewLoad(room);
  } catch (error) {
    if (currentRequest()) content.replaceChildren(node("p", "empty-panel", error?.message || String(error)));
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
  const status = node("p", "run-review-status", reviewDecisionLabel(record.decision));
  status.setAttribute("role", "status");
  const header = node("div", "run-review-header");
  header.append(
    node("strong", "", run ? `Запуск ${run.id.slice(0, 8)} · ${reviewRunStatus(run)}` : "Запуск не найден"),
    node("small", "", data.git?.branch ? `Ветка: ${data.git.branch}` : data.git?.message || (data.git?.repository === false ? "Папка вне Git" : "Git недоступен"))
  );
  page.append(header, status);

  const planCard = bbCard("План");
  if (!steps.length) {
    planCard.append(node("p", "empty-panel", planMessage ? "В ответе нет шагов плана." : "Включите режим плана в композере и отправьте задачу, чтобы получить план."));
  } else {
    const list = node("ol", "run-review-plan");
    steps.forEach((step, index) => {
      const item = node("li", reviewIsVerification(step) ? "verification" : "");
      const top = node("div", "run-review-step");
      top.append(node("span", "run-review-step-text", step));
      const statusText = run?.status === "failed" && index === steps.length - 1 ? "ошибка" : run?.status === "ok" ? "выполнено" : run?.status === "running" ? "в работе" : "ожидает";
      top.append(node("span", "run-review-step-status", statusText));
      item.append(top);
      item.append(node("small", "run-review-hint", reviewIsVerification(step) ? "Шаг проверки" : ""));
      list.append(item);
    });
    planCard.append(list);
  }
  page.append(planCard);

  const changesCard = bbCard("Изменения");
  const diffBox = node("div", "run-review-diff");
  if (!data.git) {
    changesCard.append(node("p", "empty-panel", "Git недоступен: изменения нельзя показать."));
  } else if (!data.git.repository) {
    changesCard.append(node("p", "empty-panel", data.git.message || "Папка чата не является Git-репозиторием."));
  } else if (!changes.length) {
    changesCard.append(node("p", "empty-panel", "В рабочей папке нет изменений."));
  } else {
    const list = node("div", "run-review-files");
    for (const change of changes) {
      const row = node("div", "run-review-file");
      const open = node("button", "run-review-file-button", `${change.status} · ${change.path}`);
      open.type = "button";
      open.addEventListener("click", () => void reviewOpenDiff(room.id, change.path, diffBox, record, planVersion, diffVersion, status));
      const note = settingsButton("Замечание", () => {
        reviewFocusNote(record, `file:${change.path}`, planVersion, diffVersion, status);
      }, "bb-button");
      row.append(open, note);
      list.append(row);
    }
    changesCard.append(list);
  }
  changesCard.append(diffBox);
  page.append(changesCard);

  const checkCard = bbCard("Проверка");
  if (!run) {
    checkCard.append(node("p", "empty-panel", "Запусков ещё не было."));
  } else {
    const meta = node("ul", "settings-list");
    meta.append(node("li", "", `Статус: ${reviewRunStatus(run)}`));
    if (run.duration_ms != null) meta.append(node("li", "", `Длительность: ${(run.duration_ms / 1000).toFixed(1)} с`));
    if (run.error) meta.append(node("li", "run-review-error", `Ошибка: ${run.error}`));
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
      checkCard.append(node("p", "empty-panel", "Команды проверки не записаны."));
    }
  }
  page.append(checkCard);

  const notesCard = bbCard("Замечания");
  const noteTarget = node("select", "bb-select");
  for (const [index, step] of steps.entries()) addOption(noteTarget, `step:${index + 1}`, `Шаг ${index + 1}: ${step.slice(0, 80)}`);
  for (const change of changes) addOption(noteTarget, `file:${change.path}`, `Файл: ${change.path}`);
  if (!noteTarget.options.length) addOption(noteTarget, "overall", "Общий итог");
  const noteText = node("textarea", "bb-input run-review-note-text");
  noteText.rows = 3;
  noteText.placeholder = "Что исправить или уточнить";
  const addNote = settingsButton("Добавить замечание", async () => {
    if (!reviewAddNote(record, noteTarget.value, noteText.value, planVersion, diffVersion)) return;
    noteText.value = "";
    await reviewSave(room, record, status);
    await renderRunReview(content, room);
  }, "bb-button");
  notesCard.append(noteTarget, noteText, addNote);

  const noteList = node("div", "run-review-notes");
  if (!record.notes.length) noteList.append(node("p", "empty-panel", "Замечаний нет."));
  for (const note of record.notes) {
    const item = node("div", "run-review-note");
    const stale = note.plan_version !== planVersion || note.diff_version !== diffVersion;
    item.append(node("strong", "", note.target));
    item.append(node("p", "", note.text));
    if (stale) {
      item.append(node("small", "run-review-stale", `Замечание к версии плана ${note.plan_version}, изменений ${note.diff_version}. Текущая версия отличается.`));
    }
    const remove = settingsButton("Удалить", async () => {
      record.notes = record.notes.filter((item) => item.id !== note.id);
      await reviewSave(room, record, status);
      await renderRunReview(content, room);
    }, "bb-button");
    item.append(remove);
    noteList.append(item);
  }
  notesCard.append(noteList);
  page.append(notesCard);

  const actions = node("div", "run-review-actions");
  const accept = settingsButton("Принять", async () => {
    record.decision = "accepted";
    if (await reviewSave(room, record, status)) {
      status.textContent = "Принято локально. Ветка не отправлена, PR не создан.";
    }
  }, "bb-button");
  const request = settingsButton("Запросить правки", async () => {
    if (!record.notes.length) {
      status.textContent = "Добавьте хотя бы одно замечание к шагу или изменению.";
      return;
    }
    record.decision = "changes_requested";
    if (await reviewSave(room, record, status)) {
      status.textContent = "Запрошены правки. Решение сохранено локально; агент не запущен автоматически.";
    }
  }, "bb-button");
  const cancel = settingsButton("Отменить решение", async () => {
    if (!window.confirm("Удалить решение и замечания этого запуска?")) return;
    try {
      await settingInvoke("run_review_clear", { roomId: room.id, runId: record.run_id || null });
      runReviewState.delete(room.id);
      await renderRunReview(content, room);
    } catch (error) {
      status.textContent = error?.message || String(error);
    }
  }, "bb-button");
  actions.append(accept, request, cancel);
  page.append(actions);
  content.replaceChildren(page);
}

function reviewFocusNote(record, target, planVersion, diffVersion, status) {
  const section = document.querySelector(".run-review");
  const select = section?.querySelector("select");
  if (!select) return;
  if (![...select.options].some((option) => option.value === target)) addOption(select, target, target);
  select.value = target;
  section.querySelector("textarea")?.focus();
  if (status) status.textContent = `Цель замечания: ${target}`;
}

async function reviewOpenDiff(roomId, path, box, record, planVersion, diffVersion, status) {
  box.replaceChildren(node("p", "empty-panel", "Загружаем diff…"));
  try {
    const diff = await settingInvoke("workspace_git_diff", { roomId, path });
    box.replaceChildren();
    const header = node("div", "run-review-diff-header");
    header.append(node("strong", "", path));
    const note = settingsButton("Замечание к файлу", () => reviewFocusNote(record, `file:${path}`, planVersion, diffVersion, status), "bb-button");
    header.append(note);
    box.append(header);
    if (diff.message) box.append(node("p", "empty-panel", diff.message));
    const patch = [diff.staged, diff.unstaged].filter(Boolean).join("\n");
    if (!patch) {
      box.append(node("p", "empty-panel", diff.binary ? "Двоичный файл" : diff.untracked ? "Новый файл без текстового diff" : "Текстовых изменений нет."));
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
      mark.title = "Замечание к этой строке";
      mark.addEventListener("click", () => reviewFocusNote(record, `file:${path}:${lineNumber}`, planVersion, diffVersion, status));
      row.append(number, text, mark);
      box.append(row);
    }
    if (diff.truncated) box.append(node("p", "empty-panel", "Diff показан частично."));
  } catch (error) {
    box.replaceChildren(node("p", "empty-panel", error?.message || String(error)));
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
