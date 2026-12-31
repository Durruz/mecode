"use strict";
// Раздел «Конфиги»: переносимый экспорт, предпросмотр, явный импорт и откат.
// Секреты в файл не попадают: это обеспечивает mecode_core::portable.
// Перед сохранением показывается проверка на известные форматы токенов.

let configsBusy = false;

function configsCheck(label, checked) {
  const input = node("input");
  input.type = "checkbox";
  input.checked = checked;
  input.className = "bb-check";
  const wrapper = node("label", "bb-check-row");
  wrapper.append(input, node("span", "", label));
  return { input, wrapper };
}

function configsStatus(text = "") {
  const status = node("p", "settings-status", text);
  status.setAttribute("role", "status");
  return status;
}

function configsPreviewList(values, makeInput, emptyText) {
  const list = node("div", "configs-map-list");
  if (!values.length) {
    list.append(node("p", "settings-empty", emptyText));
    return list;
  }
  for (const value of values) {
    const row = node("label", "configs-map-row");
    row.append(node("code", "", value));
    const input = makeInput(value);
    input.setAttribute("aria-label", tr`Локальная замена для ${value}`);
    row.append(input);
    list.append(row);
  }
  return list;
}

function configsMappings(kind) {
  const map = {};
  for (const input of document.querySelectorAll(`[data-configs-${kind}]`)) {
    const source = input.dataset[`configs${kind === "path" ? "Path" : "Command"}`] || input.dataset.source;
    const value = input.value.trim();
    if (value && value !== source) map[source] = value;
  }
  return map;
}

function configsScanList(scan) {
  const list = node("ul", "settings-list configs-warnings");
  for (const finding of scan.blocked || []) {
    list.append(node("li", "configs-blocked", tr`Заблокировано: ${finding.path} — ${trCore(finding.kind)} (${trCore(finding.detail)})`));
  }
  for (const finding of scan.warnings || []) {
    list.append(node("li", "", tr`Риск: ${finding.path} — ${trCore(finding.kind)}`));
  }
  if (!list.children.length) list.append(node("li", "", tr("Похожих на секреты значений не найдено.")));
  return list;
}

function configsSectionSummary(scan) {
  const labels = {
    settings: tr("Общие настройки"),
    profiles: tr("Профили"),
    projects: tr("Проекты"),
    project_permissions: tr("Правила проектов"),
    mcp_servers: tr("MCP-серверы"),
    instructions: tr("Инструкции"),
    shortcuts: tr("Горячие клавиши"),
    ui: tr("Интерфейс"),
    ui_config: tr("Оформление и панели")
  };
  return Object.entries(scan.sections || {})
    .filter(([, value]) => value)
    .map(([key, value]) => `${labels[key] || key}: ${value}`)
    .join(" · ");
}

async function renderConfigsSettings(page) {
  if (!window.__TAURI__?.core?.invoke) {
    page.append(node("p", "settings-note", tr("Раздел доступен в приложении Mecode.")));
    return;
  }
  page.classList.add("configs-page");
  recoveryPanel(page);
  let configsImport = null;
  const status = configsStatus();
  const includeSettings = configsCheck(tr("Общие настройки и профили провайдеров"), true);
  const includeUi = configsCheck(tr("Интерфейс и горячие клавиши"), true);
  const includeUiConfig = configsCheck(tr("Оформление, панели и пользовательские кнопки"), true);
  const exportScanArea = node("div", "configs-scan");
  const acknowledge = configsCheck(tr("Понимаю риск: проверка не гарантирует 100% для свободного текста"), false);
  acknowledge.wrapper.hidden = true;

  const choices = [includeSettings, includeUi, includeUiConfig];
  let warningKey = null;
  function resetApproval() {
    warningKey = null;
    acknowledge.wrapper.hidden = true;
    acknowledge.input.checked = false;
  }
  function lockExport(lock) {
    for (const choice of choices) choice.input.disabled = lock;
    acknowledge.input.disabled = lock;
    exportButton.disabled = lock || !choices.some(choice => choice.input.checked);
  }
  const exportButton = settingsButton(tr("Проверить и экспортировать…"), async () => {
    if (configsBusy) return;
    configsBusy = true;
    lockExport(true);
    status.textContent = "";
    showError("settings-error", null);
    try {
      const payload = {
        ui: includeUi.input.checked ? settingsUiSnapshot() : null,
        includeSettings: includeSettings.input.checked,
        includeUi: includeUi.input.checked,
        includeUiConfig: includeUiConfig.input.checked
      };
      const scan = await settingInvoke("configs_check_export", payload);
      exportScanArea.replaceChildren(configsScanList(scan));
      if (scan.blocked.length) {
        resetApproval();
        status.textContent = tr("Экспорт остановлен. Уберите возможные секреты из указанных полей и проверьте снова.");
        return;
      }
      const warnings = JSON.stringify(scan.warnings);
      if (scan.warnings.length && (warnings !== warningKey || !acknowledge.input.checked)) {
        warningKey = warnings;
        acknowledge.input.checked = false;
        acknowledge.wrapper.hidden = false;
        status.textContent = tr`Проверьте разделы перед сохранением: ${configsSectionSummary(scan)}.`;
        return;
      }
      const stamp = new Date().toISOString().slice(0, 10);
      const path = await window.__TAURI__.dialog.save({
        defaultPath: `mecode-config-${stamp}.json`,
        filters: [{ name: tr("Конфиг Mecode"), extensions: ["json"] }]
      });
      if (!path) return;
      const result = await settingInvoke("configs_export", {
        ...payload,
        path,
        acknowledgeWarnings: scan.warnings.length > 0 && acknowledge.input.checked
      });
      resetApproval();
      status.textContent = tr`Сохранено: ${result.path} · ${Math.ceil(result.bytes / 1024)} КиБ`;
      if (result.omitted_environment_keys.length) {
        status.append(node("small", "settings-note", tr`Не перенесены значения переменных: ${result.omitted_environment_keys.join(", ")}.`));
      }
      if (result.has_ui_config) status.append(node("small", "settings-note", tr("Оформление и панели включены в файл.")));
    } catch (error) {
      showError("settings-error", error);
    } finally {
      configsBusy = false;
      lockExport(false);
    }
  }, "bb-button");

  const options = node("div", "cfg-options");
  for (const choice of choices) {
    options.append(choice.wrapper);
    choice.input.addEventListener("change", () => {
      resetApproval();
      exportScanArea.replaceChildren();
      status.textContent = "";
      lockExport(false);
    });
  }
  exportButton.classList.add("cfg-primary");
  const exportRow = bbRow(tr("Разделы для экспорта"), tr("Перед сохранением Mecode проверит выбранные разделы на известные форматы токенов."), exportButton);
  page.append(bbCard(tr("Экспорт настроек"), exportRow, options, exportScanArea, acknowledge.wrapper, status,
    node("p", "cfg-note", tr("Ключи профилей и значения переменных среды не переносятся. Проверьте текст и аргументы команд вручную."))));

  // Импорт.
  const importStatus = configsStatus();
  const previewArea = node("div", "configs-preview");
  const applyButton = settingsButton(tr("Применить проверенный файл"), async () => {
    if (!configsImport || configsBusy) return;
    configsBusy = applyButton.disabled = true;
    showError("settings-error", null);
    try {
      if (configsImport.sections?.ui) rememberUiRollback();
      const result = await settingInvoke("configs_apply", {
        path: configsImport.path,
        expectedDigest: configsImport.digest,
        options: {
          path_map: configsMappings("path"),
          command_map: configsMappings("command"),
          replace_profiles: false
        }
      });
      if (result.ui) applyPortableUi(result.ui);
      if (result.ui_config) {
        if (typeof window.__mecodeAdoptUiConfig === "function") window.__mecodeAdoptUiConfig(result.ui_config);
        else applyUiConfig(result.ui_config);
      }
      importStatus.textContent = result.backup
        ? tr`Импорт применён. Резервная копия: ${result.backup}`
        : tr("Импорт применён.");
      const rollback = settingsButton(tr("Откатить импорт"), async () => {
        rollback.disabled = true;
        try {
          let restored = null;
          try {
            restored = await settingInvoke("configs_rollback", {});
          } catch (error) {
            if (!hasUiRollback()) throw error;
          }
          if (hasUiRollback()) restoreUiRollback();
          if (restored?.restored_ui_config && typeof window.__mecodeReloadUiConfig === "function") {
            await window.__mecodeReloadUiConfig();
          }
          localStorage.removeItem("mecode.desktop.rollback");
          importStatus.textContent = restored
            ? tr`Настройки восстановлены из ${restored.backup}`
            : tr("Интерфейс восстановлен из резервного снимка");
          showError("settings-error", null);
        } catch (error) {
          showError("settings-error", error);
        } finally {
          rollback.disabled = false;
        }
      }, "bb-button");
      importStatus.append(rollback);
      configsImport = null;
      previewArea.replaceChildren();
      applyButton.hidden = applyButton.disabled = true;
    } catch (error) {
      showError("settings-error", error);
      applyButton.disabled = false;
    } finally {
      configsBusy = false;
    }
  }, "bb-button");
  applyButton.classList.add("cfg-primary");
  applyButton.hidden = applyButton.disabled = true;

  const chooseButton = settingsButton(tr("Выбрать файл…"), async () => {
    if (configsBusy) return;
    configsBusy = chooseButton.disabled = true;
    configsImport = null;
    previewArea.replaceChildren();
    importStatus.textContent = "";
    applyButton.hidden = applyButton.disabled = true;
    showError("settings-error", null);
    try {
      const path = await window.__TAURI__.dialog.open({
        multiple: false,
        filters: [{ name: tr("Конфиг Mecode"), extensions: ["json"] }]
      });
      if (!path) return;
      const preview = await settingInvoke("configs_preview", { path });
      configsImport = { ...preview, path };
      drawPreview();
    } catch (error) {
      showError("settings-error", error);
    } finally {
      configsBusy = chooseButton.disabled = false;
    }
  }, "bb-button");

  function drawPreview() {
    previewArea.replaceChildren();
    const preview = configsImport;
    const meta = node("div", "configs-meta");
    meta.append(
      node("strong", "", tr`${preview.format} · версия ${preview.version}`),
      node("small", "", tr`Создан ${new Date(preview.created_at).toLocaleString(uiLocale)} · Mecode ${preview.app_version}`),
      node("small", "", tr`Источник: ${preview.source.host || tr("неизвестно")} (${preview.source.os || "?"})`),
      node("small", "", tr`Отпечаток файла: ${String(preview.digest || "").slice(0, 16)}…`)
    );
    const counts = node("ul", "settings-list");
    const labels = {
      profiles: tr("Профилей провайдеров"),
      projects: tr("Проектов"),
      project_permissions: tr("Правил проектов"),
      mcp_servers: tr("MCP-серверов"),
      instructions: tr("Инструкции"),
      shortcuts: tr("Горячих клавиш"),
      ui: tr("Интерфейс"),
      ui_config: tr("Оформление и панели")
    };
    for (const [key, value] of Object.entries(preview.sections)) {
      counts.append(node("li", "", `${labels[key] || key}: ${value}`));
    }
    previewArea.append(meta, counts);
    if (preview.warnings.length) {
      const warnings = node("ul", "settings-list configs-warnings");
      for (const warning of preview.warnings) warnings.append(node("li", "", trCore(warning)));
      previewArea.append(warnings);
    }
    if (preview.projects.length) {
      previewArea.append(node("h4", "", tr("Пути проектов")), configsPreviewList(preview.projects, (value) => {
        const input = node("input", "bb-input");
        input.value = value;
        input.dataset.configsPath = value;
        return input;
      }, tr("Проектов нет.")));
    }
    if (preview.commands.length) {
      previewArea.append(node("h4", "", tr("Команды запуска")), configsPreviewList(preview.commands, (value) => {
        const input = node("input", "bb-input");
        input.value = value;
        input.dataset.configsCommand = value;
        return input;
      }, tr("Команд нет.")));
    }
    if (preview.environment_keys.length || preview.mcp_environment_keys.length) {
      previewArea.append(node("p", "settings-note", tr("Значения переменных среды не переносятся. Имена перечислены только для справки.")));
    }
    previewArea.append(node("p", "settings-note", tr("Применение разрешено только для проверенного содержимого. Если файл изменится после предпросмотра, потребуется новая проверка.")));
    applyButton.hidden = false;
    applyButton.disabled = !preview.digest;
    importStatus.textContent = tr("Проверьте переназначение путей и команд, затем нажмите «Применить проверенный файл».");
  }

  page.append(
    bbCard(tr("Импорт настроек"),
      bbRow(tr("Файл конфигурации · JSON"), tr("Сначала проверьте содержимое. Изменения применятся только после подтверждения."), chooseButton),
      previewArea,
      applyButton,
      importStatus)
  );

  if (hasUiRollback()) {
    const persistentRollback = settingsButton(tr("Откатить последний импорт"), async () => {
      persistentRollback.disabled = true;
      try {
        let restored = null;
        try {
          restored = await settingInvoke("configs_rollback", {});
        } catch (error) {
          if (!hasUiRollback()) throw error;
        }
        if (hasUiRollback()) restoreUiRollback();
        if (restored?.restored_ui_config && typeof window.__mecodeReloadUiConfig === "function") {
          await window.__mecodeReloadUiConfig();
        }
        localStorage.removeItem("mecode.desktop.rollback");
        importStatus.textContent = restored
          ? tr`Настройки восстановлены из ${restored.backup}`
          : tr("Интерфейс восстановлен из резервного снимка");
        persistentRollback.remove();
        showError("settings-error", null);
      } catch (error) {
        showError("settings-error", error);
      } finally {
        persistentRollback.disabled = false;
      }
    }, "bb-button");
    importStatus.append(persistentRollback);
  }
}
