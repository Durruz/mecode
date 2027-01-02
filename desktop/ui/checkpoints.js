"use strict";

// ---- Снимки файлов: создать, посмотреть состав, вернуть выбранные ----

const checkpointsDialog = document.getElementById("checkpoints-dialog");
let checkpointState;

function checkpointTime(value) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleString(uiLocale, { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function formatBytes(bytes) {
  if (bytes < 1024) return tr`${bytes} Б`;
  if (bytes < 1024 * 1024) return tr`${Math.round(bytes / 1024)} КБ`;
  return tr`${(bytes / 1024 / 1024).toFixed(1)} МБ`;
}

function renderCheckpointsList() {
  const list = $("checkpoints-list");
  list.replaceChildren();
  if (!checkpointState.list.length) {
    list.append(node("p", "empty-panel", tr("Снимков пока нет.")));
    return;
  }
  for (const checkpoint of checkpointState.list) {
    const button = node("button", "checkpoint-item");
    button.type = "button";
    button.setAttribute("aria-pressed", String(checkpoint.id === checkpointState.selected?.id));
    const total = checkpoint.files.reduce((sum, file) => sum + file.bytes, 0);
    button.append(
      node("strong", "", checkpointTime(checkpoint.created)),
      node("span", "checkpoint-meta", tr`${checkpoint.files.length} файл. · ${formatBytes(total)}${checkpoint.skipped ? tr` · пропущено ${checkpoint.skipped}` : ""}${checkpoint.excluded_secrets ? tr` · секретов скрыто ${checkpoint.excluded_secrets}` : ""}`)
    );
    button.addEventListener("click", () => {
      checkpointState.selected = checkpoint;
      checkpointState.checked = new Set(checkpoint.files.map((file) => file.path));
      renderCheckpointsList();
      renderCheckpointDetail();
    });
    list.append(button);
  }
}

function renderCheckpointDetail() {
  const detail = $("checkpoints-detail");
  detail.replaceChildren();
  const checkpoint = checkpointState.selected;
  if (!checkpoint) {
    detail.append(node("p", "empty-panel", tr("Выберите снимок.")));
    return;
  }
  const head = node("div", "checkpoint-head");
  head.append(node("strong", "", checkpointTime(checkpoint.created)), node("span", "checkpoint-meta", checkpoint.workspace));
  detail.append(head);

  const tools = node("div", "checkpoint-tools");
  const toggle = node("button", "stats-tab", tr("Выбрать все / снять"));
  toggle.type = "button";
  toggle.addEventListener("click", () => {
    const all = checkpointState.checked.size === checkpoint.files.length;
    checkpointState.checked = all ? new Set() : new Set(checkpoint.files.map((file) => file.path));
    renderCheckpointDetail();
  });
  const restore = node("button", "stats-tab", tr`Вернуть выбранные (${checkpointState.checked.size})`);
  restore.type = "button";
  restore.disabled = checkpointState.checked.size === 0;
  restore.addEventListener("click", () => void restoreCheckpoint());
  tools.append(toggle, restore);
  detail.append(tools);

  const files = node("div", "checkpoint-files");
  const preview = node("div", "checkpoint-preview");
  preview.hidden = true;
  const visible = checkpoint.files.slice(0, 150);
  for (const file of visible) {
    const row = node("div", "checkpoint-file");
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = checkpointState.checked.has(file.path);
    box.addEventListener("change", () => {
      if (box.checked) checkpointState.checked.add(file.path);
      else checkpointState.checked.delete(file.path);
      restore.textContent = tr`Вернуть выбранные (${checkpointState.checked.size})`;
      restore.disabled = checkpointState.checked.size === 0;
    });
    const path = node("button", "checkpoint-path", file.path);
    path.type = "button";
    path.title = tr("Показать снимок и текущую версию");
    path.addEventListener("click", () => void showCheckpointPreview(checkpoint, file.path, preview));
    row.append(box, path, node("span", "checkpoint-size", formatBytes(file.bytes)));
    files.append(row);
  }
  if (checkpoint.files.length > visible.length) {
    files.append(node("p", "checkpoint-meta", tr`Показаны первые ${visible.length} из ${checkpoint.files.length}.`));
  }
  detail.append(files, preview);
  const notice = node("p", "checkpoint-notice");
  notice.id = "checkpoint-notice";
  detail.append(notice);
}

async function showCheckpointPreview(checkpoint, path, holder) {
  holder.hidden = false;
  holder.replaceChildren(node("p", "checkpoint-meta", tr("Загружаю…")));
  try {
    const preview = await request(roomPath(checkpointState.room, `/checkpoints/${encodeURIComponent(checkpoint.id)}/preview?path=${encodeURIComponent(path)}`));
    const labels = { same: tr("совпадает со снимком"), changed: tr("изменён"), missing: tr("удалён") };
    holder.replaceChildren(
      node("p", "checkpoint-status", `${preview.path} · ${labels[preview.status] || preview.status}`),
      node("div", "checkpoint-compare"),
    );
    const compare = holder.querySelector(".checkpoint-compare");
    const column = (title, text) => {
      const block = node("div", "checkpoint-version");
      block.append(node("span", "checkpoint-meta", title), node("pre", "checkpoint-text", text || tr("(пусто)")));
      return block;
    };
    compare.append(column(tr("Снимок"), preview.snapshot_text), column(tr("Сейчас"), preview.current_text));
  } catch (error) {
    holder.replaceChildren(node("p", "inline-error", errorText(error)));
  }
}

async function restoreCheckpoint() {
  const state = checkpointState;
  const checkpoint = checkpointState.selected;
  if (!checkpoint) return;
  const room = state.room;
  const paths = [...checkpointState.checked];
  if (!paths.length) return;
  if (!await confirmChatAction(tr("Вернуть файлы к снимку?"),
    tr`Снимок от ${checkpointTime(checkpoint.created)}, файлов: ${paths.length}. Текущие версии сохранятся в резервной копии.`, tr("Вернуть"))) return;
  showError("checkpoints-error", null);
  const notice = $("checkpoint-notice");
  notice.textContent = tr("Возвращаю…");
  try {
    const result = await request(roomPath(room, `/checkpoints/${encodeURIComponent(checkpoint.id)}/restore`), "POST", { paths });
    const lines = [tr`Возвращено файлов: ${result.restored.length}.`];
    if (result.unchanged?.length) lines.push(tr`Уже совпадали со снимком: ${result.unchanged.length}.`);
    if (result.backup) lines.push(tr`Резервная копия: ${result.backup}.`);
    for (const item of result.skipped.slice(0, 10)) lines.push(tr`Пропущен ${item.path}: ${trCore(item.reason)}.`);
    if (result.skipped.length > 10) lines.push(tr`И ещё пропущено: ${result.skipped.length - 10}.`);
    for (const item of (result.failed || []).slice(0, 10)) lines.push(tr`Сбой ${item.path}: ${trCore(item.reason)}.`);
    if ((result.failed || []).length > 10) lines.push(tr`И ещё сбоев: ${result.failed.length - 10}.`);
    if (checkpointState === state) notice.textContent = lines.join(" ");
  } catch (error) {
    if (checkpointState !== state) return;
    notice.textContent = "";
    showError("checkpoints-error", error);
  }
}

async function createCheckpoint() {
  const state = checkpointState;
  const button = $("checkpoint-create");
  button.disabled = true;
  button.textContent = tr("Снимаю…");
  showError("checkpoints-error", null);
  try {
    const checkpoint = await request(roomPath(state.room, "/checkpoints"), "POST");
    if (checkpointState !== state) return;
    checkpointState.list.unshift(checkpoint);
    checkpointState.selected = checkpoint;
    checkpointState.checked = new Set(checkpoint.files.map((file) => file.path));
    renderCheckpointsList();
    renderCheckpointDetail();
  } catch (error) {
    if (checkpointState === state) showError("checkpoints-error", error);
  } finally {
    if (checkpointState === state) {
      button.disabled = false;
      button.textContent = tr("Сделать снимок");
    }
  }
}

async function openCheckpoints(room = activeId) {
  if (!rooms.has(room)) return;
  const state = checkpointState = {room, list: [], selected: null, checked: new Set()};
  $("checkpoint-create").disabled = false;
  $("checkpoint-create").textContent = tr("Сделать снимок");
  renderCheckpointsList();
  renderCheckpointDetail();
  checkpointsDialog.showModal();
  try {
    state.list = await request(roomPath(room, "/checkpoints"));
    if (checkpointState !== state) return;
    if (checkpointState.list.length) {
      checkpointState.selected = checkpointState.list[0];
      checkpointState.checked = new Set(checkpointState.selected.files.map((file) => file.path));
    }
    renderCheckpointsList();
    renderCheckpointDetail();
  } catch (error) {
    if (checkpointState === state) showError("checkpoints-error", error);
  }
}

$("close-checkpoints").addEventListener("click", () => checkpointsDialog.close());
$("checkpoint-create").addEventListener("click", () => void createCheckpoint());
checkpointsDialog.addEventListener("click", (event) => {
  if (event.target === checkpointsDialog) checkpointsDialog.close();
});
