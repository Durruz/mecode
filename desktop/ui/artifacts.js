"use strict";

// ---- Результаты чата: Markdown и CSV с версиями и экспортом в проект ----

const artifactsDialog = document.getElementById("artifacts-dialog");
let artifactState;

function artifactTitle(artifact) {
  return artifact?.title || tr("Результат");
}

function artifactKindLabel(kind) {
  return kind === "csv" ? "CSV" : "Markdown";
}

function artifactVersionLabel(version) {
  return `v${version.version} · ${new Date(version.created).toLocaleString(uiLocale, { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })}`;
}

function csvTable(text) {
  const rows = text.replace(/\r/g, "").split("\n").filter((line) => line.trim() !== "");
  const table = node("table", "artifact-csv");
  rows.forEach((line, index) => {
    const cells = line.split(";").length > line.split(",").length ? line.split(";") : line.split(",");
    const row = document.createElement("tr");
    for (const cell of cells) {
      const element = document.createElement(index === 0 ? "th" : "td");
      element.textContent = cell.trim().replace(/^"|"$/g, "");
      row.append(element);
    }
    table.append(row);
  });
  return table;
}

function artifactPreview(artifact, text) {
  if (artifact.kind === "csv") return csvTable(text);
  const body = node("div", "markdown artifact-markdown");
  renderMarkdown(body, text);
  body.addEventListener("click", (event) => {
    const link = event.target.closest?.(".markdown-link[data-href]");
    if (link) openExternally(link.dataset.href);
  });
  return body;
}

function renderArtifactsList() {
  const list = $("artifacts-list");
  list.replaceChildren();
  if (!artifactState.list.length) {
    list.append(node("p", "empty-panel", tr("Результатов пока нет.")));
    return;
  }
  for (const artifact of artifactState.list) {
    const button = node("button", "artifact-item");
    button.type = "button";
    button.dataset.artifactId = artifact.id;
    button.setAttribute("aria-pressed", String(artifact.id === artifactState.selected?.id));
    const head = node("span", "artifact-item-head");
    head.append(node("strong", "", artifact.title), node("span", "artifact-kind", artifactKindLabel(artifact.kind)));
    const meta = node("span", "artifact-item-meta", tr`${artifact.versions.length} верс. · v${artifact.versions.at(-1)?.version ?? 1}`);
    if (artifact.exported_to) meta.append(node("span", "artifact-exported", artifact.exported_to));
    button.append(head, meta);
    button.addEventListener("click", () => void selectArtifact(artifact.id));
    list.append(button);
  }
}

function renderArtifactDetail() {
  const detail = $("artifacts-detail");
  detail.replaceChildren();
  const artifact = artifactState.selected;
  if (!artifact) {
    detail.append(node("p", "empty-panel", tr("Выберите результат или сохраните новый.")));
    $("artifact-version").disabled = true;
    return;
  }
  $("artifact-version").disabled = false;
  const header = node("div", "artifact-detail-head");
  header.append(node("strong", "", artifact.title), node("span", "artifact-kind", artifactKindLabel(artifact.kind)));
  const versions = node("div", "artifact-versions");
  for (const version of artifact.versions) {
    const chip = node("button", "stats-tab", `v${version.version}`);
    chip.type = "button";
    chip.setAttribute("aria-pressed", String(version.version === artifactState.version));
    chip.title = artifactVersionLabel(version);
    chip.addEventListener("click", () => void selectArtifact(artifact.id, version.version));
    versions.append(chip);
  }
  const actions = node("div", "artifact-detail-actions");
  const exportButton = node("button", "stats-tab", tr("Экспорт в проект"));
  exportButton.type = "button";
  exportButton.addEventListener("click", () => void exportArtifact(artifact));
  actions.append(exportButton);
  if (artifact.exported_to) {
    const open = node("button", "stats-tab", tr("Открыть файл"));
    open.type = "button";
    open.addEventListener("click", () => openInViewer(artifact.exported_to));
    actions.append(open, node("code", "artifact-path", artifact.exported_to));
  }
  detail.append(header, versions, actions, artifactPreview(artifact, artifactState.text));
}

async function loadArtifacts() {
  const state = artifactState;
  showError("artifacts-error", null);
  try {
    state.list = await request(roomPath(state.room, "/artifacts"));
  } catch (error) {
    if (artifactState === state) showError("artifacts-error", error);
    return;
  }
  if (artifactState !== state) return;
  if (!artifactState.selected || !artifactState.list.some((item) => item.id === artifactState.selected.id)) {
    artifactState.selected = artifactState.list[0] || null;
    artifactState.version = null;
    artifactState.text = "";
    if (artifactState.selected) await selectArtifact(artifactState.selected.id);
  }
  renderArtifactsList();
  renderArtifactDetail();
}

async function selectArtifact(id, version) {
  const state = artifactState;
  const artifact = artifactState.list.find((item) => item.id === id);
  if (!artifact) return;
  const target = version ?? artifact.versions.at(-1)?.version ?? 1;
  try {
    const payload = await request(roomPath(state.room, `/artifacts/${encodeURIComponent(id)}/versions/${target}`));
    if (artifactState !== state) return;
    artifactState.selected = artifact;
    artifactState.version = payload.version;
    artifactState.text = payload.text;
  } catch (error) {
    if (artifactState === state) showError("artifacts-error", error);
    return;
  }
  renderArtifactsList();
  renderArtifactDetail();
}

async function createArtifact() {
  const state = artifactState;
  const title = $("artifact-title").value.trim();
  const kind = $("artifact-kind").value;
  const text = $("artifact-text").value;
  showError("artifacts-error", null);
  try {
    const artifact = await request(roomPath(state.room, "/artifacts"), "POST", { title, kind, text });
    if (artifactState !== state) return;
    $("artifact-title").value = "";
    $("artifact-text").value = "";
    artifactState.selected = artifact;
    artifactState.version = artifact.versions.at(-1)?.version ?? 1;
    artifactState.text = text;
    await loadArtifacts();
    if (artifactState === state) await selectArtifact(artifact.id);
  } catch (error) {
    if (artifactState === state) showError("artifacts-error", error);
  }
}

async function addArtifactVersion() {
  const state = artifactState;
  const artifact = artifactState.selected;
  const text = $("artifact-text").value;
  if (!artifact) return;
  showError("artifacts-error", null);
  try {
    const updated = await request(roomPath(state.room, `/artifacts/${encodeURIComponent(artifact.id)}/versions`), "POST", { text });
    if (artifactState !== state) return;
    $("artifact-text").value = "";
    artifactState.selected = updated;
    await loadArtifacts();
    if (artifactState === state) await selectArtifact(updated.id);
  } catch (error) {
    if (artifactState === state) showError("artifacts-error", error);
  }
}

async function exportArtifact(artifact) {
  const state = artifactState;
  showError("artifacts-error", null);
  try {
    const result = await request(roomPath(state.room, `/artifacts/${encodeURIComponent(artifact.id)}/export`), "POST", { version: state.version });
    if (artifactState !== state) return;
    artifactState.selected = { ...artifact, exported_to: result.path };
    artifactState.list = artifactState.list.map((item) => item.id === artifact.id ? { ...item, exported_to: result.path } : item);
    renderArtifactsList();
    renderArtifactDetail();
  } catch (error) {
    if (artifactState === state) showError("artifacts-error", error);
  }
}

async function openArtifacts(room = activeId) {
  if (!rooms.has(room)) return;
  artifactState = {room, list: [], selected: null, version: null, text: ""};
  renderArtifactsList();
  renderArtifactDetail();
  artifactsDialog.showModal();
  await loadArtifacts();
}

$("close-artifacts").addEventListener("click", () => artifactsDialog.close());
$("artifact-form").addEventListener("submit", (event) => {
  event.preventDefault();
  void createArtifact();
});
$("artifact-version").addEventListener("click", () => void addArtifactVersion());
artifactsDialog.addEventListener("click", (event) => {
  if (event.target === artifactsDialog) artifactsDialog.close();
});
