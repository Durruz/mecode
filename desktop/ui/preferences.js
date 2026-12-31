"use strict";
// Keep section identities in settingsSections; links and shortcuts refer to those same IDs.
const linuxPreferences = globalThis.MECODE_OS === "linux";
const preferenceIntro = {
  accounts:tr("Для каждого провайдера можно выбрать свой аккаунт. Смена действует на следующие запросы во всех чатах."),
  general:tr("Параметры новых чатов, поведение агентов и терминала."),
  "first-setup":linuxPreferences?tr("Выберите инструменты Linux. Установка начнётся только после подтверждения."):tr("Выберите инструменты для Windows. Установка начнётся только после подтверждения."),
  appearance:tr("Выберите рабочее пространство и настройте цвета. Свои палитры доступны в дизайне Mecode."),
  "appearance-editor":tr("Шрифты, анимации, размеры панелей и кнопки. Проверьте изменения перед сохранением."),
  projects:tr("Сохранённые проекты, папки чатов и правила работы агентов."),
  files:tr("Выберите рабочую папку для просмотра файлов. Чат не переключится."),
  git:tr("Ветка, изменения и префикс новых веток чатов."),
  "pull-requests":tr("Проверка статуса запроса на слияние в GitHub для выбранного репозитория."),
  "ai-services":tr("Настройте, как Mecode автоматически называет переписки."),
  context:tr("Сколько токенов уходит в каждом запросе и что из этого можно убрать. Меньше контекст, медленнее тратится лимит."),
  "codex-provider":tr("Возможности Codex CLI. Изменения сохраняются сразу."),
  "claude-code":tr("Скорость, браузер и отображение команд Claude Code."),
  usage:tr("Доступные лимиты и расход токенов за выбранный период."),
  concurrency:tr("Общее число агентов, которые могут одновременно работать во всех чатах. Оставьте поле пустым, чтобы снять ограничение."),
  "provider-retry":tr("Повтор запуска при временной недоступности провайдера."),
  instructions:tr("Правила для всех проектов. Для отдельной папки задайте инструкции в разделе «Проекты»."),
  questions:tr("Как показывать вопросы агента в чате. Ответы не отправляются автоматически."),
  providers:tr("Модели и разрешения по умолчанию для новых чатов. В открытом чате их можно менять отдельно."),
  agents:tr("Настройте подключения и добавьте собственный API для Claude Code."),
  "acp-agent":tr("Профили внешних программ с поддержкой Agent Client Protocol."),
  experiments:tr("FreeHand — встроенный агент. Он выполняет команды без песочницы."),
  guide:tr("Найдите ответ или перейдите сразу к нужному параметру."),
  memory:tr("Общий контекст рабочей папки и библиотека сохранённых заметок."),
  updates:linuxPreferences?tr("Версия приложения и инструменты Linux."):tr("Версия приложения и обновления инструментов Windows."),
  configs:tr("Резервные копии, диагностика и перенос чатов, проектов и настроек."),
  keyboard:tr("Нажмите на сочетание, затем введите новые клавиши. Сочетания считаются по физической клавише, раскладка не важна."),
  storage:tr("Архив и удаление старых чатов. Перед очисткой сохраните важные переписки."),
  environment:tr("Значения сохраняются в локальной конфигурации. Не публикуйте файлы с секретами."),
  notifications:tr("Уведомление приходит, когда агент закончил ход, а окно Mecode не в фокусе. Клик по уведомлению открывает чат."),
  connections:tr("Локальные серверы и облачные API. Каждое подключение появится в чате отдельным агентом."),
  automations:tr("Запросы, которые Mecode сам отправляет в выбранный чат по расписанию."),
  workflows:tr("Запросы из нескольких шагов. Выбранный агент выполнит их по порядку в отдельном чате."),
  browser:tr("Ссылки из чата и просмотр страниц рядом с перепиской."),
  machines:tr("Этот компьютер и доступ к чатам с телефона в домашней сети."),
  computer:tr("Агент сам открывает программы, нажимает кнопки и печатает. О каждой программе сначала спрашивает вас."),
  remote:tr("Mecode целиком в браузере телефона, дома и в дороге. Телефон привязывается один раз."),
  "ai-plugins":tr("MCP-серверы — внешние инструменты для ACP-агентов. Для Claude Code (включая Opus), Codex или FreeHand разрешите доступ на карточке сервера и откройте новый чат."),
  "ai-skills":tr("Создайте навык или импортируйте SKILL.md. Чтобы добавить инструкции в сообщение, выберите «Навыки» в чате."),
  extensions:tr("Шаблоны, панели и команды, которые добавляются в окно Mecode."),
  community:tr("Страница проекта на GitHub: ошибки, выпуски и исходный код.")
};
const preferenceGlyphs = {
  general:'M3 6h6m4 0h8M3 12h12m4 0h2M3 18h3m4 0h11M9 4h4v4H9zM15 10h4v4h-4zM6 16h4v4H6z',
  'first-setup':'m4 20 12-12-3-3L1 17zM19 3v4m-2-2h4M7 3v4M5 5h4M18 14v6m-3-3h6',
  configs:'M6 3h8l5 5v13H6zM14 3v6h5M9 13h7M9 17h4',
  appearance:'M21 11a9 9 0 1 0-9 10c6 0-2-7 5-7q4 0 4-3M7 11h.5M10 7h.5M15 7h.5',
  'appearance-editor':'M3 4h18v16H3zM3 9h18M10 9v11',
  keyboard:'M2 5h20v14H2zM6 9h.1M10 9h.1M14 9h.1M18 9h.1M6 12h.1M10 12h.1M14 12h.1M18 12h.1M8 15h8',
  notifications:'M6 10a6 6 0 0 1 12 0c0 3 1 6 3 7H3c2-1 3-4 3-7M10 20q2 2 4 0',
  updates:'M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4',
  guide:'M3 4q6-2 9 1 4-3 9-1v15q-6-2-9 1-4-3-9-1zM12 5v15',
  providers:'M3 4h18v6H3zM3 14h18v6H3zM7 7h.1M7 17h.1',
  connections:'M9 15l6-6M10.5 6.5l1.7-1.7a4 4 0 0 1 5.7 5.7l-1.7 1.7M13.5 17.5l-1.7 1.7a4 4 0 0 1-5.7-5.7l1.7-1.7',
  accounts:'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8M4.5 20c0-3.7 3.3-5.5 7.5-5.5s7.5 1.8 7.5 5.5',
  context:'M4 6h16M4 12h10M4 18h5M17 11v9m-3.5-3.500 3.500 3.500 3.500-3.500',
  'claude-code':'M12 4v16M5.1 8l13.8 8M18.900 8 5.1 16',
  'codex-provider':'M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14',
  'pull-requests':'M6 8.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5m0 0v12M18 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5m0 0V9q0-3-3-3h-3m2.5-2.5L12 6l2.5 2.5',
  computer:'M3 5h18v11H3zM9 20h6M12 16v4M8.500 8.500l3 2.500-3 2.500M13.500 13.500h3',
  agents:'M4 7h16v13H4zM12 3v4M9 12v2M15 12v2M2 12h2M20 12h2',
  'ai-services':'M11 3q1 8 9 9-8 1-9 9-1-8-9-9 8-1 9-9M19 2v5m-2-3h4',
  'acp-agent':'M2 5h20v14H2zM6 9l3 3-3 3m6 0h5',
  usage:'M4 20V9M10 20V4M16 20v-7M22 20V7',
  concurrency:'M4 4.5h16M4 10h16M4 16h16m-3.5-3.5 3.5 3.5-3.5 3.5',
  projects:'M3 5h7l2 3h9v12H3zM3 11h18',
  files:'M9 3h11v14H9zM5 7H3v14h12v-1',
  git:'M6 3v13m0 0a3 3 0 1 0 .1 0M18 3a3 3 0 1 0 .1 0M18 9q0 7-12 7',
  memory:'M3 7q9 5 18 0v11q-9 5-18 0zM3 7q0-6 9-5t9 5M3 12q9 5 18 0',
  storage:'M3 4h18v5H3zM5 9v11h14V9M10 13h4',
  environment:'M9 3H7v6q0 3-4 3 4 0 4 3v6h2M15 3h2v6q0 3 4 3-4 0-4 3v6h-2',
  automations:'M12 3a9 9 0 1 0 .1 0M12 7v5l4 2',
  extensions:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 17h7m-3.5-3v7',
  experiments:'M8 3h8m-6 0v7L4 20q0 1 1 1h14q1 0 1-1l-6-10V3M8 14h8',
  machines:'M3 4h18v13H3zM7 21h10m-5 0v-4',remote:'M6 2h12v20H6zM10 18h4',
  browser:'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0h18M12 3q-8 9 0 18 8-9 0-18',
  community:'M3 4h18v13H9l-5 4V4M8 9h8M8 13h5',
  instructions:'M5 4h14v16H5zM9 8h6M9 12h6M9 16h3',
  questions:'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M9 9a3 3 0 1 1 5 2l-2 2v1m0 3h.1',
  'provider-retry':'M4 10a8 8 0 1 1 0 5M4 4v6h6',
  workflows:'M4 3h6v6H4zM14 15h6v6h-6zM7 9v9h7',
  "ai-skills":"M12 3l2.5 6.5L21 12l-6.5 2.5L12 21l-2.5-6.5L3 12l6.5-2.5z",
  "ai-plugins":'M3 10h18l-3-6H6zM5 10v10h14V10M10 20v-6h4v6'
};
function preferenceIcon(id) {
  const svg = sidebarGlyph('more');
  svg.setAttribute('stroke-width', '1.7');
  svg.firstChild.setAttribute('d', preferenceGlyphs[id] || preferenceGlyphs.general);
  return svg;
}
function initPreferenceNavigation() {
  $('prefs-jump').onchange = e => { if (e.target.value) void openSettingsSection(e.target.value); };
  $('prefs-version').onclick = () => void openSettingsSection('updates');
  $('prefs-help').onclick = () => void openSettingsSection('guide');
  $('settings-dialog').addEventListener('keydown', e => {
    if (e.ctrlKey && !e.shiftKey && !e.altKey && e.code === 'KeyF') {
      e.preventDefault(); $('settings-search').focus(); $('settings-search').select();
    }
  });
  if (window.__TAURI__?.core?.invoke) settingInvoke('settings_version').then(v => {
    $('prefs-version').textContent = `v${v}`;
  }).catch(() => {});
}
function preferenceShortcuts() {
  const row = node('div', 'prefs-links');
  for (const [id,label,description] of [['first-setup',tr('Мастер настройки'),tr('Программы и GitHub')], ['appearance',tr('Внешний вид'),tr('Дизайн и палитра')], ['experiments','FreeHand',tr('Подключение и MCP')]]) {
    if (!settingsSections.some(([key]) => key === id)) continue;
    const link = settingsButton('', () => void openSettingsSection(id), 'prefs-link');
    link.append(preferenceIcon(id), node('strong','',label),node('small','',description));row.append(link);
  }
  return row;
}

const mecodeHelpTopics = [
  ['first-setup',tr('С чего начать работу с Mecode?'), linuxPreferences?tr('Запустите мастер настройки. Выберите инструменты, добавьте агента и войдите в аккаунт. Затем откройте папку проекта и создайте чат.'):tr('Запустите мастер: выберите дизайн и нужные инструменты Windows. Мастер покажет найденные программы и обновления WinGet. Можно пропустить любой шаг. Откройте проект, укажите папку и создайте первый чат.')],
  ['accounts',tr('Как подключить Codex или Claude Code?'), tr('Установите нужный CLI. В разделе «Аккаунты» выберите провайдера, добавьте профиль и войдите в браузере. Основной профиль использует стандартный вход CLI.')],
  ['experiments',tr('Как настроить FreeHand и выбрать модель?'), linuxPreferences?tr('Для FreeHand нужны Python 3.10+, Git и Bash. В экспериментальных функциях выберите модель и настройте вход через ChatGPT или OPENAI_API_KEY.'):tr('Для Windows нужны Python 3.10+ и Git Bash. В «Экспериментальных функциях» войдите через ChatGPT или настройте OPENAI_API_KEY. Выберите модель и добавьте профиль. Для @freehand требуется «Полный доступ»: команды выполняются без песочницы. Выбирайте только доверенные проекты.')],
  ['providers',tr('Чем отличаются «С проверкой», «Команда» и «Автопилот»?'), tr('Режим выбирают в списке над полем ввода, а в окне доски — в его заголовке. «С проверкой»: один агент делает, второй проверяет, первый исправляет. «Команда»: руководитель делит большую задачу на части, исполнители делают их одновременно в копиях проекта, проверяющий сверяет всё вместе. Вы утверждаете план и решаете, когда перенести правки в проект. «Автопилот»: один агент идёт к вашей цели шаг за шагом, пока не дойдёт до неё или до предела времени и шагов. Подходят Claude, Codex и модели через API. Чтобы сменить агента или его доступ, нажмите на карточку в поле ввода.')],
  ['ai-plugins',tr('Как подключить MCP и браузерные инструменты?'), tr('Добавьте локальный сервер в разделе «Плагины для ИИ». Browser Use и Agent Browser можно выбрать в мастере. Для FreeHand отдельно разрешите каждый сервер в «Экспериментальных функциях». Поддерживается локальный транспорт stdio. Не включайте незнакомые команды.')],
  ['keyboard',tr('Как работает доска чатов?'), tr('Доска (Alt+4) — холст, на котором рядом лежат чаты, заметки и сайты. Пишите прямо в окне чата. Режим, например «С проверкой», выбирают в заголовке окна. Потяните за точку на любой стороне окна к другому чату: вместе с вашим следующим сообщением его агент получит последний ответ соседа. Щёлкните по проводу и включите «Ждать ответа»: ваше сообщение подождёт, пока сосед не закончит. Напишите там же задание, и чат начнёт сам, как только сосед ответит. Кнопка в углу окна разворачивает его на весь холст, та же кнопка или Esc сворачивает. Обведите окна с Shift и нажмите «Обсудить вместе», чтобы спросить всех сразу. Объяснение с картинкой открывает кнопка «?» внизу доски.')],
  ['general',tr('Как прикреплять папки и большие файлы?'), tr('Перетащите их из Проводника или нажмите «+». Файлы до 100 МиБ включительно копируются при отправке. Папки и файлы большего размера передаются по пути. Агент обращается к оригиналу с учётом разрешений. После перемещения файла ссылка перестанет работать.')],
  ['memory',tr('Как сохранить решение для других агентов?'), tr('Нажмите «Запомнить» у сообщения или откройте «+ → Память и карта проекта». Проверьте текст, закрепите важную заметку и сохраните её. Во вкладке «Контекст» видно, какие заметки подходят к текущему черновику. Карта включается в память после сохранения.')],
  ['general',tr('Как изменить запрос или передать задачу?'), tr('Редактирование сообщения создаёт ветку, не меняя исходный чат. При передаче задачи другому агенту отправьте недавнюю историю или проверьте и отредактируйте сводку. Текст черновика сохраняется локально, вложения после перезапуска нужно прикрепить заново.')],
  ['keyboard',tr('Где выбрать модель и добавить в избранное?'), tr('Нажмите название модели у поля ввода. Введите часть названия или ID, затем нажмите Enter. Звезда закрепит модель вверху списка без переключения. Для FreeHand кнопка «Обновить» повторно запрашивает каталог.')],
  ['git',tr('Как скачать проект с GitHub?'), tr('Откройте терминал в правой панели и нажмите «↓ GitHub». Вставьте ссылку или владелец/репозиторий. Выберите клонирование, ZIP либо файлы релиза. Проверьте подготовленную команду и запустите её сами.')],
  ['appearance-editor',tr('Как изменить дизайн и отключить анимации?'), tr('В «Внешнем виде» доступны Mecode, Orbit, Studio и Paper. В «Оформлении и панелях» измените ширину, размер шрифта и параметры движения. Приложение учитывает системный режим уменьшенного движения.')],
  ['configs',tr('Как перенести данные на другой компьютер?'), tr('Экспорт настроек переносит конфигурацию, но не заменяет резервные копии чатов и проектов. Сохраните их отдельно. Архив .mchat включает копии вложений, но не оригиналы по пути. Резервные копии и каталог %APPDATA%\\mecode могут содержать конфиденциальные данные.')],
  ['updates',tr('Как обновить Mecode?'), linuxPreferences?tr('В настройках откройте обновления. Если подписанный AppImage недоступен, скачайте файл для Linux с GitHub и замените его после закрытия Mecode.'):tr('Сравните установленную версию с последним релизом GitHub. Скачайте x64-setup.exe, проверьте его SHA-256 по файлу .sha256, закройте Mecode и запустите установщик. Архив исходников Source code не является установщиком.')]
];
function renderGuideSettings(page) {
  const search = node('input', 'help-search');
  search.type = 'search'; search.placeholder = tr('Например, FreeHand, вложения или GitHub');
  search.setAttribute('aria-label',tr('Поиск по справке'));
  const list = node('div','help-topics');
  const count = node('span','help-total');count.setAttribute('role','status');
  const labels = new Map(settingsSections.map(([id,label]) => [id,label])), topics = mecodeHelpTopics.filter(([id]) => labels.has(id));
  const head = settingsHeading(tr('Частые вопросы'),count);
  function display() {
    const words = search.value.toLowerCase().replaceAll('ё','е').trim().split(/\s+/);
    list.replaceChildren();
    for (const [id,title,body] of topics) {
      const text = `${title} ${body} ${labels.get(id)}`.toLowerCase().replaceAll('ё','е');
      if (!words.every(word => text.includes(word))) continue;
      const card = node('details','help-topic');
      const summary = node('summary');summary.append(preferenceIcon(id),node('span','',title),sidebarGlyph('down'));
      const main = node('div');main.append(node('p','',body),settingsButton(`${labels.get(id)} →`,()=>void openSettingsSection(id),'help-link'));
      card.append(summary,main);list.append(card);
    }
    count.textContent = tr`${list.childElementCount} из ${topics.length}`;
    if (!list.childElementCount) list.append(node('p','settings-empty',tr('Ничего не найдено. Попробуйте другое слово.')));
    else if (list.childElementCount === 1) list.firstChild.open = true;
  }
  search.addEventListener('input',display);display();
  const footer = node('div','settings-row');
  for (const [label,path] of [[tr('Руководство ↗'),'blob/main/docs/USER-GUIDE.md'],[tr('Сообщить об ошибке ↗'),'issues/new']]) {
    footer.append(settingsButton(label,()=>void openMecodeUrl(`https://github.com/Durruz/mecode/${path}`),'bb-button'));
  }
  page.append(search,head,list,footer);
}
