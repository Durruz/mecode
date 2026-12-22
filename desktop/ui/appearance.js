"use strict";
// Графический конфиг: темы, шрифты, размеры, анимации, панели и кнопки.
// Файл `ui-config.json` можно править здесь, вручную или агентом.

let uiConfigState = null;
let uiConfigSaved = null;
let uiConfigBusy = false;
let uiConfigStartPanelDone = false;
let uiConfigPanelState = null;
let uiConfigStamp = null;
let uiConfigExternalError = "";

function cloneUiConfig(config) {
  return JSON.parse(JSON.stringify(config));
}

function uiConfigSelect(options, value, onChange) {
  const select = node("select", "bb-select");
  for (const [key, label] of options) addOption(select, key, label);
  select.value = value;
  select.addEventListener("change", () => onChange(select.value));
  return select;
}

function uiConfigToggle(label, checked, onChange) {
  const input = node("input");
  input.type = "checkbox";
  input.className = "bb-switch";
  input.checked = checked;
  input.setAttribute("role", "switch");
  input.setAttribute("aria-label", label);
  input.addEventListener("change", () => onChange(input.checked));
  const row = node("label", "bb-row");
  const text = node("div", "bb-row-text");
  text.append(node("strong", "", label));
  row.append(text, input);
  return row;
}

function uiConfigNumber(label, value, min, max, step, onChange) {
  const input = node("input", "bb-input");
  input.type = "number";
  input.min = String(min);
  input.max = String(max);
  input.step = String(step);
  input.value = String(value);
  input.addEventListener("change", () => {
    const number = Number(input.value);
    if (Number.isFinite(number)) onChange(number);
  });
  return bbRow(label, "", input);
}

function applyUiConfig(config) {
  if (!config) return;
  uiConfigState = config;
  const appearance = config.appearance || {};
  const root = document.documentElement;
  if (!settingsPreferences.theme || appearance.theme) settingsPreferences.theme = appearance.theme || settingsPreferences.theme;
  if (appearance.theme) settingsPreferences.theme = appearance.theme;
  if (appearance.palette) settingsPreferences.palette = appearance.palette;
  if (appearance.color_mode) settingsPreferences.colorMode = appearance.color_mode;
  if (appearance.text_size) settingsPreferences.textSize = appearance.text_size;
  applySettingsPreferences();
  applyDisplayFont(appearance.font_family || "system");
  root.dataset.animations = String(appearance.animations !== false && !appearance.reduce_motion);
  root.style.fontSize = `${(appearance.text_size === "large" ? 16 : 14) * (Number(appearance.font_scale) || 1)}px`;
  root.style.setProperty("--ui-line-height", String(Number(appearance.line_height) || 1.45));
  root.style.setProperty("--ui-radius", `${Number.isInteger(appearance.corner_radius) ? appearance.corner_radius : 8}px`);
  if (appearance.accent) {
    root.style.setProperty("--accent", appearance.accent);
    root.style.setProperty("--accent-hover", appearance.accent);
  } else {
    root.style.removeProperty("--accent");
    root.style.removeProperty("--accent-hover");
  }
  if (typeof applyPanelWidths === "function") {
    applyPanelWidths({ sidebar: config.panels?.sidebar_width ?? null, inspector: config.panels?.inspector_width ?? null });
  }
  if (typeof setPanelVisibility === "function" && $("sidebar") && $("inspector")) {
    // Панели помнят последнее состояние пользователя в localStorage. Конфиг даёт
    // значения только для нового профиля и когда его переключают в настройках,
    // иначе после перезапуска скрытая панель снова открывалась бы.
    const panels = config.panels || {};
    for (const id of ["sidebar", "inspector"]) {
      if (typeof panels[id] !== "boolean") continue;
      const firstApply = uiConfigPanelState === null;
      if (firstApply) {
        if (savedDesign() !== "classic" || localStorage.getItem(layoutKey(id)) !== null) continue;
      } else if (panels[id] === uiConfigPanelState[id]) {
        continue;
      }
      setPanelVisibility($(id), panels[id], $(id === "sidebar" ? "navigation-toggle" : "inspector-toggle"));
    }
    uiConfigPanelState = { sidebar: panels.sidebar, inspector: panels.inspector };
    if (savedDesign() === "classic" && !uiConfigStartPanelDone && config.panels?.start_panel && typeof selectPanel === "function") {
      uiConfigStartPanelDone = true;
      selectPanel(config.panels.start_panel);
    }
  }
  renderCustomActions();
}

function customActionStatus(message, error = false) {
  const status = $("custom-action-status");
  if (!status) return;
  status.textContent = message || "";
  status.classList.toggle("error", Boolean(error));
}

async function runCustomButton(button) {
  const action = button.action || {};
  if (action.kind === "prompt") {
    if (!activeId) {
      customActionStatus("Сначала откройте чат", true);
      return;
    }
    const text = String(action.text || "");
    if (typeof draft !== "undefined" && draft) {
      draft.setRangeText(text, draft.selectionStart, draft.selectionEnd, "end");
      drafts?.set(activeId, draft.value);
      draft.dispatchEvent(new Event("input", { bubbles: true }));
      draft.focus();
    }
    customActionStatus(`Вставлено: ${button.label}`);
    return;
  }
  if (action.kind !== "command") return;
  const workspace = rooms.get(activeId)?.workspace || "";
  if (!workspace) {
    customActionStatus("Сначала выберите рабочую папку чата", true);
    return;
  }
  const command = [action.program, ...(action.args || [])].join(" ");
  if (!await confirmChatAction("Запустить команду?", `${button.label}\n${command}\n\nПапка: ${workspace}`, "Запустить")) return;
  try {
    await settingInvoke("ui_config_run", { buttonId: button.id, workspace });
    customActionStatus(`Запущено: ${button.label}`);
  } catch (error) {
    customActionStatus(error.message || String(error), true);
  }
}

function renderCustomActions() {
  const container = $("custom-actions");
  if (!container) return;
  container.replaceChildren();
  const buttons = uiConfigState?.buttons || [];
  if (!buttons.length) {
    container.hidden = true;
    return;
  }
  container.hidden = false;
  for (const button of buttons) {
    const control = node("button", "custom-action", button.label);
    control.type = "button";
    control.title = button.description || (button.action?.kind === "command" ? "Запустить команду" : "Вставить текст");
    control.addEventListener("click", () => void runCustomButton(button));
    container.append(control);
  }
  const status = node("span", "custom-action-status");
  status.id = "custom-action-status";
  status.setAttribute("role", "status");
  container.append(status);
}

function renderUiConfigEditor(page) {
  if (!window.__TAURI__?.core?.invoke) {
    page.append(node("p", "settings-note", "Редактор доступен в приложении Mecode."));
    return;
  }
  const status = configsStatus();
  page.classList.add("ui-appearance-page");
  const fileCard = node("section", "bb-card");
  fileCard.hidden = true;
  const fileStatus = configsStatus();
  const editArea = node("div", "ui-config-editor");
  page.append(fileCard, editArea, status);
  const onExternalChange = () => { if (!uiConfigBusy) void load(false); };
  const onExternalError = (event) => {
    status.textContent = event.detail || "Внешняя правка ui-config не применена";
  };
  // Only the visible editor may react to changes in the file on disk.
  const events = new AbortController();
  window.addEventListener("mecode-ui-config-changed", onExternalChange, { signal: events.signal });
  window.addEventListener("mecode-ui-config-error", onExternalError, { signal: events.signal });
  const observer = new MutationObserver(() => {
    if (!page.isConnected) {
      events.abort();
      observer.disconnect();
    }
  });
  observer.observe($("settings-content"), {childList: true});

  async function load(apply = true) {
    try {
      const view = await settingInvoke("ui_config_get");
      if (!page.isConnected) return;
      status.textContent = "";
      uiConfigSaved = cloneUiConfig(view.config);
      if (apply) applyUiConfig(cloneUiConfig(view.config));
      drawFile(view);
      drawEditor(cloneUiConfig(view.config));
      if (uiConfigExternalError) status.textContent = uiConfigExternalError;
      showError("settings-error", null);
    } catch (error) {
      showError("settings-error", error);
      fileCard.hidden = true;
      editArea.replaceChildren();
      const recovery = node("div", "ui-config-recovery");
      recovery.append(node("p", "settings-note", "Файл не применён. Его можно сбросить к значениям по умолчанию или вернуть предыдущую версию."));
      const reset = settingsButton("Сбросить файл", async () => {
        try {
          const view = await settingInvoke("ui_config_reset");
          uiConfigSaved = cloneUiConfig(view.config);
          applyUiConfig(cloneUiConfig(view.config));
          drawFile(view);
          drawEditor(cloneUiConfig(view.config));
          status.textContent = "Файл сброшен к значениям по умолчанию";
          showError("settings-error", null);
        } catch (failure) {
          showError("settings-error", failure);
        }
      }, "bb-button");
      const rollback = settingsButton("Вернуть предыдущую версию", async () => {
        try {
          const view = await settingInvoke("ui_config_rollback");
          uiConfigSaved = cloneUiConfig(view.config);
          applyUiConfig(cloneUiConfig(view.config));
          drawFile(view);
          drawEditor(cloneUiConfig(view.config));
          status.textContent = "Файл восстановлен";
          showError("settings-error", null);
        } catch (failure) {
          showError("settings-error", failure);
        }
      }, "bb-button");
      recovery.append(reset, rollback);
      editArea.append(recovery);
    }
  }

  function drawFile(view) {
    fileCard.hidden = false;
    fileStatus.textContent = "";
    const body = node("div", "bb-card-body ui-file-body");
    const title = node("div", "ui-file-title");
    const state = node("span", "ui-file-state", view.exists ? "На диске" : "Не создан");
    state.classList.toggle("saved", view.exists);
    title.append(preferenceIcon("configs"), node("strong", "", "ui-config.json"), state);
    const path = node("code", "ui-config-path", view.path);
    const note = node("p", "ui-file-note", view.exists
      ? "После правки файла вне Mecode нажмите «Перечитать»."
      : "Файл появится после первого сохранения настроек.");
    const actions = node("div", "ui-config-actions");
    const reload = settingsButton("Перечитать", () => void load(true), "bb-button");
    reload.title = "Загрузить настройки с диска и отменить предпросмотр";
    const open = settingsButton("Открыть файл", () => {
      void settingInvoke("ui_config_open").catch((error) => showError("settings-error", error));
    }, "bb-button");
    open.disabled = !view.exists;
    const copy = settingsButton("Скопировать путь", async () => {
      try {
        await navigator.clipboard.writeText(view.path);
        fileStatus.textContent = "Путь скопирован";
      } catch {
        fileStatus.textContent = "Не удалось скопировать. Выделите путь выше и нажмите Ctrl+C.";
      }
    }, "bb-button");
    actions.append(reload, open, copy);
    body.append(title, path, note, actions, fileStatus);
    fileCard.replaceChildren(body);
  }

  function drawEditor(config) {
    editArea.replaceChildren();
    const appearance = config.appearance;
    const panels = config.panels;
    const changed = () => {
      applyUiConfig(config);
      status.textContent = "Предпросмотр. Нажмите «Сохранить», чтобы записать файл.";
    };

    const theme = uiConfigSelect(
      [["", "Как в обычных настройках"], ["graphite", "Графит"], ["slate", "Сланец"], ["warm", "Тёплая"]],
      appearance.theme, (value) => { appearance.theme = value; changed(); });
    const palette = uiConfigSelect(
      [["", "Как в обычных настройках"], ...bbPalettes],
      appearance.palette, (value) => { appearance.palette = value; changed(); });
    const mode = uiConfigSelect(
      [["", "Как в обычных настройках"], ["system", "Системная"], ["light", "Светлая"], ["dark", "Тёмная"]],
      appearance.color_mode, (value) => { appearance.color_mode = value; changed(); });
    const font = uiConfigSelect(
      [["system", "Системный"], ["sans", "Без засечек"], ["serif", "С засечками"], ["mono", "Моноширинный"]],
      appearance.font_family, (value) => { appearance.font_family = value; changed(); });
    const size = uiConfigSelect(
      [["normal", "Обычный"], ["large", "Крупный"]],
      appearance.text_size, (value) => { appearance.text_size = value; changed(); });

    editArea.append(
      bbCard("Внешний вид",
        bbRow("Фон тёмной темы", "По умолчанию используется фон из раздела «Внешний вид».", theme),
        bbRow("Палитра", "По умолчанию используется палитра из раздела «Внешний вид».", palette),
        bbRow("Режим цвета", "Системный, светлый или тёмный.", mode),
        bbRow("Шрифт", "Семейство шрифта интерфейса.", font),
        bbRow("Размер текста", "Базовый размер интерфейса.", size),
        uiConfigNumber("Масштаб шрифта", appearance.font_scale, 0.75, 1.5, 0.05, (value) => { appearance.font_scale = value; changed(); }),
        uiConfigNumber("Межстрочный интервал", appearance.line_height, 1.1, 2, 0.05, (value) => { appearance.line_height = value; changed(); }),
        uiConfigNumber("Скругление углов, px", appearance.corner_radius, 0, 24, 1, (value) => { appearance.corner_radius = value; changed(); }),
        bbRow("Акцентный цвет", "Пустой — цвет выбранной темы.", (() => {
          const input = node("input", "bb-input");
          input.value = appearance.accent || "";
          input.placeholder = "#6688ee";
          input.addEventListener("change", () => { appearance.accent = input.value.trim(); changed(); });
          return input;
        })()),
        uiConfigToggle("Анимации", appearance.animations, (value) => { appearance.animations = value; changed(); }),
        uiConfigToggle("Уменьшить движение", appearance.reduce_motion, (value) => { appearance.reduce_motion = value; changed(); })
      ),
      bbCard("Панели",
        uiConfigToggle("Список чатов", panels.sidebar, (value) => { panels.sidebar = value; changed(); }),
        uiConfigToggle("Панель контекста", panels.inspector, (value) => { panels.inspector = value; changed(); }),
        uiConfigNumber("Ширина списка чатов, px", panels.sidebar_width ?? 244, 180, 480, 1, (value) => { panels.sidebar_width = value; changed(); }),
        uiConfigNumber("Ширина панели контекста, px", panels.inspector_width ?? 320, 260, 900, 1, (value) => { panels.inspector_width = value; changed(); }),
        bbRow("Панель при запуске", "Что открыть в правой панели.", uiConfigSelect(
          [["events", "Действия"], ["workspace", "Сведения"], ["changes", "Изменения"], ["files", "Файлы"], ["terminal", "Терминал"], ["plugins", "Плагины"]],
          panels.start_panel, (value) => { panels.start_panel = value; changed(); }))
      )
    );

    const buttonHeading = node("div", "ui-buttons-heading");
    const buttonCount = node("strong");
    const intro = node("div", "bb-row-text");
    intro.append(buttonCount, node("small", "", "Добавьте шаблон текста или команду над полем сообщения."));
    function field(title, control, full = false) {
      const label = node("label", full ? "ui-button-field ui-field-wide" : "ui-button-field");
      label.append(node("span", "", title), control);
      return label;
    }
    const list = node("div", "ui-buttons-list");
    const drawButtons = () => {
      list.replaceChildren();
      buttonCount.textContent = `Кнопки в чате · ${config.buttons.length} из 24`;
      add.disabled = config.buttons.length >= 24;
      config.buttons.forEach((button, index) => {
        const row = node("div", "ui-button-row");
        const label = node("input", "bb-input");
        label.value = button.label;
        label.setAttribute("aria-label", "Название кнопки");
        label.addEventListener("change", () => { button.label = label.value; changed(); });
        const kind = uiConfigSelect(
          [["prompt", "Вставить текст"], ["command", "Запустить команду"]],
          button.action.kind, (value) => {
            button.action = value === "prompt"
              ? { kind: "prompt", text: "" }
              : { kind: "command", program: "", args: [], cwd: null };
            drawButtons();
            changed();
          });
        const remove = settingsButton("Удалить", () => {
          config.buttons.splice(index, 1);
          drawButtons();
          changed();
        }, "bb-button");
        row.append(field("Название", label), field("Действие", kind));
        if (button.action.kind === "prompt") {
          const text = node("textarea", "bb-input ui-button-text");
          text.value = button.action.text || "";
          text.rows = 2;
          text.placeholder = "Текст, который попадёт в поле ввода";
          text.addEventListener("change", () => { button.action.text = text.value; changed(); });
          row.append(field("Текст для вставки", text, true));
        } else {
          const program = node("input", "bb-input");
          program.value = button.action.program || "";
          program.placeholder = "Программа (без оболочки)";
          program.addEventListener("change", () => { button.action.program = program.value; changed(); });
          const args = node("input", "bb-input");
          args.value = (button.action.args || []).join(" ");
          args.placeholder = "Аргументы через пробел";
          args.addEventListener("change", () => { button.action.args = args.value.trim() ? args.value.trim().split(/\s+/) : []; changed(); });
          const cwd = node("input", "bb-input");
          cwd.value = button.action.cwd || "";
          cwd.placeholder = "Подпапка (необязательно)";
          cwd.addEventListener("change", () => { button.action.cwd = cwd.value.trim() || null; changed(); });
          row.append(field("Программа", program), field("Аргументы", args), field("Рабочая папка", cwd, true));
        }
        const description = node("input", "bb-input");
        description.value = button.description || "";
        description.placeholder = "Подсказка (необязательно)";
        description.addEventListener("change", () => { button.description = description.value; changed(); });
        remove.setAttribute("aria-label", `Удалить кнопку ${index + 1}`);
        row.append(field("Подсказка при наведении", description), remove);
        list.append(row);
      });
      list.hidden = !config.buttons.length;
    };
    const add = settingsButton("Добавить кнопку", () => {
      if (config.buttons.length >= 24) {
        showError("settings-error", new Error("Можно добавить до 24 кнопок"));
        return;
      }
      config.buttons.push({
        id: `custom-${Date.now().toString(36)}`,
        label: "Новая кнопка",
        description: "",
        action: { kind: "prompt", text: "" },
        confirm: false
      });
      drawButtons();
      changed();
      list.lastElementChild?.querySelector("input")?.select();
    }, "bb-button");
    drawButtons();
    buttonHeading.append(intro, add);
    const buttonsCard = bbCard("Пользовательские кнопки", buttonHeading, list,
      node("p", "ui-buttons-note", "Команды запускаются без оболочки и только после подтверждения. Импорт настроек не запускает код."));
    editArea.append(buttonsCard);

    const actions = node("div", "ui-config-footer");
    const save = settingsButton("Сохранить", async () => {
      if (uiConfigBusy) return;
      uiConfigBusy = save.disabled = true;
      try {
        const view = await settingInvoke("ui_config_save", { config });
        uiConfigSaved = cloneUiConfig(view.config);
        applyUiConfig(cloneUiConfig(view.config));
        status.textContent = `Сохранено: ${view.path}`;
        showError("settings-error", null);
        drawFile(view);
      } catch (error) {
        showError("settings-error", error);
      } finally {
        uiConfigBusy = save.disabled = false;
      }
    }, "bb-button");
    const cancel = settingsButton("Отменить предпросмотр", () => {
      applyUiConfig(cloneUiConfig(uiConfigSaved));
      void load(false);
    }, "bb-button");
    const reset = settingsButton("Значения по умолчанию", async () => {
      if (uiConfigBusy) return;
      uiConfigBusy = true;
      try {
        const view = await settingInvoke("ui_config_reset");
        uiConfigSaved = cloneUiConfig(view.config);
        applyUiConfig(cloneUiConfig(view.config));
        drawFile(view);
        drawEditor(cloneUiConfig(view.config));
        status.textContent = "Сброшено к значениям по умолчанию";
      } catch (error) {
        showError("settings-error", error);
      } finally {
        uiConfigBusy = false;
      }
    }, "bb-button");
    const rollback = settingsButton("Откатить файл", async () => {
      if (uiConfigBusy) return;
      uiConfigBusy = true;
      try {
        const view = await settingInvoke("ui_config_rollback");
        uiConfigSaved = cloneUiConfig(view.config);
        applyUiConfig(cloneUiConfig(view.config));
        drawFile(view);
        drawEditor(cloneUiConfig(view.config));
        status.textContent = "Восстановлена предыдущая версия файла";
      } catch (error) {
        showError("settings-error", error);
      } finally {
        uiConfigBusy = false;
      }
    }, "bb-button");
    save.classList.add("ui-config-save");
    const edits = node("div", "ui-config-actions");
    const versions = node("div", "ui-config-actions");
    edits.append(save, cancel);
    versions.append(reset, rollback);
    actions.append(edits, versions);
    editArea.append(actions);
  }

  void load(true);
}

window.__mecodeAdoptUiConfig = (config) => {
  if (!config) return;
  uiConfigSaved = cloneUiConfig(config);
  applyUiConfig(cloneUiConfig(config));
  uiConfigExternalError = "";
};

window.__mecodeReloadUiConfig = async () => {
  if (!window.__TAURI__?.core?.invoke) return;
  const view = await settingInvoke("ui_config_get");
  uiConfigSaved = cloneUiConfig(view.config);
  applyUiConfig(cloneUiConfig(view.config));
  uiConfigExternalError = "";
  window.dispatchEvent(new CustomEvent("mecode-ui-config-changed"));
};

function uiConfigStampKey(stamp) {
  if (!stamp) return "";
  return `${Boolean(stamp.exists)}:${stamp.modified ?? "none"}:${stamp.nanos ?? 0}`;
}

async function pollUiConfig() {
  if (!window.__TAURI__?.core?.invoke) return;
  try {
    const stamp = await settingInvoke("ui_config_mtime");
    if (!stamp || typeof stamp.modified === "undefined") return;
    const key = uiConfigStampKey(stamp);
    if (key === uiConfigStamp) return;
    uiConfigStamp = key;
    if (!stamp.exists) return;
    if (uiConfigBusy) return;
    try {
      const view = await settingInvoke("ui_config_get");
      uiConfigSaved = cloneUiConfig(view.config);
      applyUiConfig(cloneUiConfig(view.config));
      uiConfigExternalError = "";
      window.dispatchEvent(new CustomEvent("mecode-ui-config-changed"));
    } catch (error) {
      // Битый файл не должен ломать текущее оформление: оставляем последнее
      // рабочее состояние и показываем ошибку в редакторе.
      uiConfigExternalError = `Файл изменён извне, но не применён: ${error?.message || error}`;
      window.dispatchEvent(new CustomEvent("mecode-ui-config-error", { detail: uiConfigExternalError }));
    }
  } catch {
    // Команда недоступна в непривилегированном окружении.
  }
}

async function initializeUiConfig() {
  if (!window.__TAURI__?.core?.invoke) return;
  try {
    const view = await settingInvoke("ui_config_get");
    applyUiConfig(cloneUiConfig(view.config));
    uiConfigStamp = uiConfigStampKey(await settingInvoke("ui_config_mtime"));
  } catch {
    // Конфиг не обязателен: обычные настройки продолжают работать.
  }
}

void initializeUiConfig();
window.setInterval(() => void pollUiConfig(), 2000);
