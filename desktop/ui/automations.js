async function renderAutomationsSettings(page) {
  const list = node("div");
  const title = node("input");
  title.required = true;
  const room = node("select");
  room.required = true;
  const prompt = node("textarea");
  prompt.rows = 5;
  prompt.required = true;
  const kind = settingsSelect([["interval", "Через интервал"], ["daily", "Ежедневно"]], "interval");
  const minutes = node("input");
  minutes.type = "number";
  minutes.min = 5;
  minutes.max = 10080;
  minutes.step = 1;
  const time = node("input");
  time.type = "time";
  const weekdays = node("div", "settings-days");
  const dayInputs = [["1", "Пн"], ["2", "Вт"], ["3", "Ср"], ["4", "Чт"], ["5", "Пт"], ["6", "Сб"], ["7", "Вс"]].map(([value, label]) => {
    const box = node("input");
    box.type = "checkbox";
    box.value = value;
    const wrap = node("label", "settings-check");
    wrap.append(box, node("span", "", label));
    weekdays.append(wrap);
    return box;
  });
  const catchUp = node("input");
  catchUp.type = "checkbox";
  const catchUpField = node("label", "settings-check");
  catchUpField.append(catchUp, node("span", "", "Догонять пропущенный запуск после простоя"));
  const enabled = node("input");
  enabled.type = "checkbox";
  const enabledField = node("label", "settings-check");
  enabledField.append(enabled, node("span", "", "Включено"));

  const minutesField = settingsField("Интервал в минутах", minutes);
  const timeField = settingsField("Местное время", time);
  const daysField = settingsField("Дни недели (пусто — каждый день)", weekdays);
  function updateScheduleFields() {
    const daily = kind.value === "daily";
    minutesField.hidden = minutes.disabled = daily;
    timeField.hidden = time.disabled = !daily;
    daysField.hidden = !daily;
    minutes.required = !daily;
    time.required = daily;
  }
  kind.addEventListener("change", updateScheduleFields);

  const editor = node("section", "project-section");
  const heading = node("h5");
  let editingId;
  let editRevision = 0;
  function edit(entry) {
    editRevision += 1;
    editingId = entry?.id;
    heading.textContent = entry ? "Редактирование автоматизации" : "Новая автоматизация";
    title.value = entry?.title ?? "";
    prompt.value = entry?.prompt ?? "";
    kind.value = entry?.schedule.kind ?? "interval";
    minutes.value = entry?.schedule.minutes ?? 60;
    time.value = entry?.schedule.time ?? "09:00";
    enabled.checked = entry?.enabled ?? true;
    catchUp.checked = entry?.catch_up ?? false;
    const savedDays = entry?.weekdays ?? [];
    for (const box of dayInputs) box.checked = savedDays.includes(Number(box.value));

    room.replaceChildren();
    addOption(room, "", "Выберите чат");
    for (const chat of rooms.values()) {
      if (!chat.archived && !chat.workflow) addOption(room, chat.id, chat.title || chat.id);
    }
    if (entry && ![...room.options].some((option) => option.value === entry.room_id)) {
      const chat = rooms.get(entry.room_id);
      addOption(room, entry.room_id, chat ? `${chat.title || chat.id} · недоступен` : "Чат не найден");
    }
    room.value = entry?.room_id ?? "";
    updateScheduleFields();
    editor.querySelector(".settings-status").textContent = "";
  }

  function action(label, handler) {
    const button = settingsButton(label, async () => {
      button.disabled = true;
      showError("settings-error", null);
      try {
        await handler();
      } catch (error) {
        if (page.isConnected) showError("settings-error", error);
      } finally {
        button.disabled = false;
      }
    });
    return button;
  }

  let refreshRevision = 0;
  async function refresh() {
    const revision = ++refreshRevision;
    const entries = await settingInvoke("automations_list");
    if (revision !== refreshRevision) return;
    const cards = entries.map((entry) => {
      const card = node("section", "project-card");
      const chat = rooms.get(entry.room_id);
      const dayNames = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
      const days = (entry.weekdays || []).map((day) => dayNames[day - 1]).filter(Boolean).join(", ");
      const zone = typeof entry.utc_offset_minutes === "number"
        ? `UTC${entry.utc_offset_minutes >= 0 ? "+" : "−"}${Math.abs(entry.utc_offset_minutes / 60).toFixed(entry.utc_offset_minutes % 60 ? 2 : 0)}`
        : "местный пояс";
      const schedule = (entry.schedule.kind === "daily"
        ? `В ${entry.schedule.time}${days ? ` · ${days}` : " · ежедневно"}`
        : `Каждые ${entry.schedule.minutes} мин.`) + ` · ${zone}${entry.catch_up ? " · догон" : ""}`;
      const lastRun = entry.last_run ? new Date(entry.last_run).toLocaleString() : "Запусков пока нет";
      card.append(
        node("strong", "", entry.title),
        node("p", "", `${chat?.title || "Чат не найден"} · ${schedule} · ${entry.enabled ? "Включено" : "Выключено"}`),
        node("small", "", [lastRun, entry.last_status].filter(Boolean).join(" · "))
      );
      const actions = node("div", "settings-row");
      actions.append(
        settingsButton("Редактировать", () => {
          edit(entry);
          title.focus();
        }),
        action("Запустить сейчас", async () => {
          await settingInvoke("automations_run_now", { id: entry.id });
          await refresh();
        }),
        action("Удалить", async () => {
          if (!await confirmChatAction("Удалить автоматизацию?", `«${entry.title}» больше не будет запускаться.`, "Удалить")) return;
          await settingInvoke("automations_delete", { id: entry.id });
          if (editingId === entry.id) edit();
          await refresh();
        })
      );
      card.append(actions);
      return card;
    });
    list.replaceChildren(...(cards.length ? cards : [node("p", "settings-empty", "Автоматизаций пока нет")]));
  }

  const top = node("div", "settings-row");
  top.append(settingsButton("＋ Новая автоматизация", () => {
    edit();
    title.focus();
  }), action("Обновить", refresh));
  editor.append(heading);
  settingsForm(editor, [
    settingsField("Название", title),
    settingsField("Чат", room),
    settingsField("Промпт", prompt),
    settingsField("Расписание", kind),
    minutesField,
    timeField,
    daysField,
    catchUpField,
    enabledField
  ], "Сохранить", async () => {
    const revision = editRevision;
    const entry = await settingInvoke("automations_save", {
      entry: {
        id: editingId,
        title: title.value,
        room_id: room.value,
        prompt: prompt.value,
        schedule: kind.value === "daily"
          ? { kind: "daily", time: time.value }
          : { kind: "interval", minutes: minutes.valueAsNumber },
        weekdays: kind.value === "daily" ? dayInputs.filter((box) => box.checked).map((box) => Number(box.value)) : [],
        utc_offset_minutes: -new Date().getTimezoneOffset(),
        catch_up: catchUp.checked,
        enabled: enabled.checked
      }
    });
    if (revision === editRevision) {
      editingId = entry.id;
      heading.textContent = "Редактирование автоматизации";
    }
    await refresh();
  });
  edit();
  page.replaceChildren(top, list, editor);
  await refresh();
}
