"use strict";

const freehandProfile = "mecode:freehand";
// Резервный список из Microsoft FreeHand 0.1.5 (session.CONTEXT_WINDOWS). Не означает доступ по тарифу.
const freehandOfflineModels = ["gpt-6.1-sol", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-astra",
  "gpt-6-sol", "gpt-6-luna", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"];
let freehandCatalogCache = null;

// Запрашиваем только при открытии списка. Не смешиваем API разных рабочих папок.
function loadFreehandCatalog(roomId, refresh = false) {
  const cached = freehandCatalogCache;
  if (!refresh && cached?.roomId === roomId && Date.now() - cached.at < 300000) return cached.promise;
  const entry = { roomId, at: Date.now() };
  entry.promise = settingInvoke("freehand_models", { roomId }).then((models) => {
    if (!models?.length) throw new Error(tr("У провайдера нет доступных чат-моделей."));
    return models;
  }).catch((error) => {
    if (freehandCatalogCache === entry) freehandCatalogCache = null;
    throw error;
  });
  freehandCatalogCache = entry;
  return entry.promise;
}

function freehandEntries(saved, catalog, current) {
  const known = new Map((catalog || []).map((model) => [model.id, model]));
  const ids = new Set([saved[0], ...known.keys(), ...saved, current].filter(Boolean));
  return Array.from(ids, (id) => {
    const model = known.get(id);
    return { id, name: model?.name || id, is_default: id === saved[0],
      efforts: model?.efforts?.length ? model.efforts : ["low", "medium", "high"] };
  });
}

function freehandModelPicker(saved) {
  let selected = saved[0] || freehandOfflineModels[0];
  let catalog = [];
  let edited = false;
  const box = node("div", "fh-picker");
  const title = node("div", "fh-line");
  const count = node("span", "fh-count");
  title.append(node("strong", "", tr("Модель по умолчанию")), count);
  const search = node("input", "fh-search");
  search.type = "search";
  search.placeholder = tr("Найти модель или ввести свой ID…");
  search.setAttribute("aria-label", tr("Поиск моделей FreeHand"));
  const list = node("div", "fh-list");
  list.setAttribute("role", "group");
  list.setAttribute("aria-label", tr("Выбор модели FreeHand"));
  const hint = node("small", "fh-subtle", tr("Все модели доступны в чате. Здесь выберите стартовую для новых чатов."));
  box.append(title, search, list, hint);

  function draw() {
    const entries = freehandEntries([selected, ...saved], catalog);
    const query = search.value.trim();
    const filtered = entries.filter((item) => `${item.name} ${item.id}`.toLowerCase().includes(query.toLowerCase()));
    count.textContent = query ? tr`${filtered.length} из ${entries.length}` : String(entries.length);
    list.replaceChildren();
    for (const { id, name } of filtered) {
      const button = node("button", "fh-option");
      button.type = "button";
      button.title = id;
      button.setAttribute("aria-pressed", String(selected === id));
      const text = node("span");
      text.append(node("strong", "", name));
      if (name !== id) text.append(node("small", "fh-subtle", id));
      button.append(text);
      button.addEventListener("click", () => {
        selected = id;
        edited = true;
        for (const option of list.children) option.setAttribute("aria-pressed", String(option === button));
      });
      list.append(button);
    }
    if (!filtered.length) {
      if (/^[a-zA-Z0-9._:/\[\]-]{1,100}$/.test(query)) {
        list.append(settingsButton(tr`Использовать ID «${query}»`, () => {
          selected = query;
          edited = true;
          search.value = "";
          draw();
        }, "bb-button"));
      } else list.append(node("p", "fh-subtle", tr("Ничего не найдено. Проверьте ID модели.")));
    }
  }
  search.addEventListener("input", draw);
  search.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      list.querySelector("button")?.click();
    }
  });
  draw();
  return {
    box,
    models: () => [selected, ...saved.filter((id) => id !== selected && !catalog.some((model) => model.id === id))].slice(0, 32),
    update(models) {
      catalog = models;
      if (!edited && !saved.length && catalog.length) selected = catalog[0].id;
      draw();
    },
  };
}

async function renderFreehandSettings(page) {
  const config = await request("/api/settings");
  const profiles = Object.entries(config.acp_profiles?.entries || {}).filter(([, p]) => p.launch.bin === freehandProfile && !p.freehand_source);
  const header = node("section", "fh-header");
  const info = node("div", "fh-info");
  const linux = globalThis.MECODE_OS === "linux";
  const version = node("small", "fh-subtle", linux ? "Linux · Python 3.10+ · Bash" : tr("Windows · Python 3.10+ и Git Bash"));
  info.append(node("strong", "", "Microsoft FreeHand"), version);
  const connection = node("span", "fh-badge");
  const refresh = settingsButton(tr("Обновить"), () => inspect(false), "bb-button");
  refresh.title = tr("Проверить подключение и обновить модели");
  const login = settingsButton(tr("Войти через ChatGPT"), () => inspect(true), "bb-button");
  const actions = node("div", "fh-actions");
  actions.append(connection, login, refresh);
  header.append(node("span", "fh-mark", "FH"), info, actions);
  const status = node("p", "fh-status");
  status.setAttribute("role", "status");
  page.append(header, status);
  const pickers = [];
  const save = async (id, patch) => {
    await saveCoreSettings({ acp_profiles: { entries: { [id]: patch } } });
    if (page.isConnected) await openSettingsSection("experiments");
  };
  function form(id, profile) {
    const card = node("form", "fh-profile");
    const picker = freehandModelPicker(profile?.launch.args || []);
    pickers.push(picker);
    const label = node("label", "fh-alias");
    const alias = node("input");
    alias.required = true;
    alias.pattern = "[a-z][a-z0-9_]{0,31}";
    alias.maxLength = 32;
    alias.title = tr("Строчные латинские буквы, цифры и подчёркивания. Сначала буква.");
    alias.value = profile?.alias || "freehand";
    label.append(node("span", "", tr("Упоминание")), node("span", "fh-subtle", "@"), alias);
    const footer = node("div", "fh-footer");
    footer.append(label);
    if (id) {
      const toggle = settingsButton(profile.archived ? tr("Включить FreeHand") : tr("Отключить FreeHand"), async () => {
        toggle.disabled = true;
        try { await save(id, { archived: !profile.archived }); }
        catch (error) { showError("settings-error", error); }
        finally { toggle.disabled = false; }
      }, "bb-button");
      footer.append(toggle);
    }
    const submit = node("button", "send", id ? tr("Сохранить") : tr("Добавить FreeHand"));
    submit.type = "submit";
    footer.append(submit);
    card.append(picker.box, footer);
    card.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (submit.disabled) return;
      submit.disabled = true;
      try {
        await save(id || `acp-${crypto.randomUUID()}`, { name: profile?.name || "FreeHand", alias: alias.value.trim(),
          launch: { bin: freehandProfile, args: picker.models() } });
      } catch (error) { showError("settings-error", error); }
      finally { submit.disabled = false; }
    });
    page.append(card);
  }
  if (!profiles.length) form();
  for (const [id, profile] of profiles) form(id, profile);
  const note = node("div", "fh-notice");
  note.append(node("strong", "", tr("Только для доверенных проектов")),
    node("span", "", tr("В чате выберите FreeHand и подтвердите «Полный доступ». Команды выполняются без песочницы и подтверждений. В режиме плана агент не запускается.")));
  page.append(note);
  if (typeof renderFreehandMcp === "function") void renderFreehandMcp(page).catch(error=>showError("settings-error", error));

  async function inspect(signIn) {
    login.disabled = refresh.disabled = true;
    connection.textContent = tr("Проверка…");
    connection.classList.remove("connected");
    status.hidden = !signIn;
    status.textContent = signIn ? tr("Завершите вход в браузере…") : "";
    let info;
    try {
      info = await settingInvoke("freehand_setup", { login: signIn });
      version.textContent = `v${info.version} · ${linux ? "Linux · Bash" : "Windows · Git Bash"}`;
      const ready = info.chat_url || info.chatgpt || info.api_key;
      connection.classList.toggle("connected", ready);
      connection.textContent = info.chat_url ? tr("Свой API") : info.chatgpt ? tr("ChatGPT подключён") : info.api_key ? "OpenAI API" : tr("Нет входа");
      login.hidden = Boolean(info.chat_url || info.chatgpt);
      status.hidden = false;
      status.textContent = tr("Загружаем модели…");
      if (!ready) throw new Error(tr("Войдите через ChatGPT или задайте OPENAI_API_KEY."));
      const models = await loadFreehandCatalog(null, true);
      for (const picker of pickers) picker.update(models);
      status.hidden = true;
    } catch (error) {
      if (!info) connection.textContent = tr("Нет подключения");
      const fallback = info && !info.chat_url && !info.api_key;
      if (fallback) for (const picker of pickers) picker.update(freehandOfflineModels.map((id) => ({ id })));
      status.textContent = `${errorText(error)} ${fallback ? tr("Резервный список: доступ зависит от тарифа.") : tr("Можно указать ID вручную.")}`;
      status.hidden = false;
    } finally { login.disabled = refresh.disabled = false; }
  }
  await inspect(false);
}
