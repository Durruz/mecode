"use strict";

// ---- Снимки файлов: создать, посмотреть состав, вернуть выбранные ----

const checkpointsDialog = document.getElementById("checkpoints-dialog");
const checkpointState = { list: [], selected: null, checked: new Set() };

function checkpointTime(value) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleString("ru-RU", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} Б`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} КБ`;
  return `${(bytes / 1024 / 1024).toFixed(1)} МБ`;
}

function renderCheckpointsList() {
  const list = $("checkpoints-list");
  list.replaceChildren();
  if (!checkpointState.list.length) {
    list.append(node("p", "empty-panel", "Снимков пока нет."));
    return;
  }
  for (const checkpoint of checkpointState.list) {
    const button = node("button", "checkpoint-item");
    button.type = "button";
    button.setAttribute("aria-pressed", String(checkpoint.id === checkpointState.selected?.id));
    const total = checkpoint.files.reduce((sum, file) => sum + file.bytes, 0);
    button.append(
      node("strong", "", checkpointTime(checkpoint.created)),
      node("span", "checkpoint-meta", `${checkpoint.files.length} файл. · ${formatBytes(total)}${checkpoint.skipped ? ` · пропущено ${checkpoint.skipped}` : ""}${checkpoint.excluded_secrets ? ` · секретов скрыто ${checkpoint.excluded_secrets}` : ""}`)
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
    detail.append(node("p", "empty-panel", "Выберите снимок."));
    return;
  }
  const head = node("div", "checkpoint-head");
  head.append(node("strong", "", checkpointTime(checkpoint.created)), node("span", "checkpoint-meta", checkpoint.workspace));
  detail.append(head);

  const tools = node("div", "checkpoint-tools");
  const toggle = node("button", "stats-tab", "Выбрать все / снять");
  toggle.type = "button";
  toggle.addEventListener("click", () => {
    const all = checkpointState.checked.size === checkpoint.files.length;
    checkpointState.checked = all ? new Set() : new Set(checkpoint.files.map((file) => file.path));
    renderCheckpointDetail();
  });
  const restore = node("button", "stats-tab", `Вернуть выбранные (${checkpointState.checked.size})`);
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
      restore.textContent = `Вернуть выбранные (${checkpointState.checked.size})`;
      restore.disabled = checkpointState.checked.size === 0;
    });
    const path = node("button", "checkpoint-path", file.path);
    path.type = "button";
    path.title = "Показать снимок и текущую версию";
    path.addEventListener("click", () => void showCheckpointPreview(checkpoint, file.path, preview));
    row.append(box, path, node("span", "checkpoint-size", formatBytes(file.bytes)));
    files.append(row);
  }
  if (checkpoint.files.length > visible.length) {
    files.append(node("p", "checkpoint-meta", `Показаны первые ${visible.length} из ${checkpoint.files.length}.`));
  }
  detail.append(files, preview);
  const notice = node("p", "checkpoint-notice");
  notice.id = "checkpoint-notice";
  detail.append(notice);
}

async function showCheckpointPreview(checkpoint, path, holder) {
  holder.hidden = false;
  holder.replaceChildren(node("p", "checkpoint-meta", "Загружаю…"));
  try {
    const preview = await request(roomPath(activeId, `/checkpoints/${encodeURIComponent(checkpoint.id)}/preview?path=${encodeURIComponent(path)}`));
    const labels = { same: "совпадает со снимком", changed: "изменён", missing: "удалён" };
    holder.replaceChildren(
      node("p", "checkpoint-status", `${preview.path} · ${labels[preview.status] || preview.status}`),
      node("div", "checkpoint-compare"),
    );
    const compare = holder.querySelector(".checkpoint-compare");
    const column = (title, text) => {
      const block = node("div", "checkpoint-version");
      block.append(node("span", "checkpoint-meta", title), node("pre", "checkpoint-text", text || "(пусто)"));
      return block;
    };
    compare.append(column("Снимок", preview.snapshot_text), column("Сейчас", preview.current_text));
  } catch (error) {
    holder.replaceChildren(node("p", "inline-error", error.message || String(error)));
  }
}

async function restoreCheckpoint() {
  const checkpoint = checkpointState.selected;
  if (!checkpoint) return;
  const room = activeId;
  const paths = [...checkpointState.checked];
  if (!paths.length) return;
  if (!await confirmChatAction("Вернуть файлы к снимку?",
    `Снимок от ${checkpointTime(checkpoint.created)}, файлов: ${paths.length}. Текущие версии сохранятся в резервной копии.`, "Вернуть")) return;
  showError("checkpoints-error", null);
  const notice = $("checkpoint-notice");
  notice.textContent = "Возвращаю…";
  try {
    const result = await request(roomPath(room, `/checkpoints/${encodeURIComponent(checkpoint.id)}/restore`), "POST", { paths });
    const lines = [`Возвращено файлов: ${result.restored.length}.`];
    if (result.unchanged?.length) lines.push(`Уже совпадали со снимком: ${result.unchanged.length}.`);
    if (result.backup) lines.push(`Резервная копия: ${result.backup}.`);
    for (const item of result.skipped.slice(0, 10)) lines.push(`Пропущен ${item.path}: ${item.reason}.`);
    if (result.skipped.length > 10) lines.push(`И ещё пропущено: ${result.skipped.length - 10}.`);
    for (const item of (result.failed || []).slice(0, 10)) lines.push(`Сбой ${item.path}: ${item.reason}.`);
    if ((result.failed || []).length > 10) lines.push(`И ещё сбоев: ${result.failed.length - 10}.`);
    notice.textContent = lines.join(" ");
  } catch (error) {
    notice.textContent = "";
    showError("checkpoints-error", error);
  }
}

async function createCheckpoint() {
  const button = $("checkpoint-create");
  button.disabled = true;
  button.textContent = "Снимаю…";
  showError("checkpoints-error", null);
  try {
    const checkpoint = await request(roomPath(activeId, "/checkpoints"), "POST");
    checkpointState.list.unshift(checkpoint);
    checkpointState.selected = checkpoint;
    checkpointState.checked = new Set(checkpoint.files.map((file) => file.path));
    renderCheckpointsList();
    renderCheckpointDetail();
  } catch (error) {
    showError("checkpoints-error", error);
  } finally {
    button.disabled = false;
    button.textContent = "Сделать снимок";
  }
}

async function openCheckpoints() {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  if (!activeId || !rooms.get(activeId)) return;
  checkpointState.list = [];
  checkpointState.selected = null;
  checkpointState.checked = new Set();
  renderCheckpointsList();
  renderCheckpointDetail();
  checkpointsDialog.showModal();
  try {
    checkpointState.list = await request(roomPath(activeId, "/checkpoints"));
    if (checkpointState.list.length) {
      checkpointState.selected = checkpointState.list[0];
      checkpointState.checked = new Set(checkpointState.selected.files.map((file) => file.path));
    }
    renderCheckpointsList();
    renderCheckpointDetail();
  } catch (error) {
    showError("checkpoints-error", error);
  }
}

$("checkpoints-open").addEventListener("click", () => void openCheckpoints());
$("close-checkpoints").addEventListener("click", () => checkpointsDialog.close());
$("checkpoint-create").addEventListener("click", () => void createCheckpoint());
checkpointsDialog.addEventListener("click", (event) => {
  if (event.target === checkpointsDialog) checkpointsDialog.close();
});
