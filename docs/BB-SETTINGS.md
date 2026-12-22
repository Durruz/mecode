# Настройки bb: полный справочник (для себя)

Исторический журнал сверки BB. Параметры текущей версии Mecode приведены в [справочнике настроек](SETTINGS.md).

Источник: бандл установленного bb (`SettingsView`, `ProjectsSettingsSection`, `MachineSettingsView`, `ProjectDetailSettingsView`, `SettingsSidebar`) и встроенные плагины (`builtin-plugins/*`), плюс скриншот настроек. Названия на английском как в bb, в скобках перевод. Значения по умолчанию указаны, только если видны на скриншоте или в коде.

Статус в Mecode: `есть` / `часть` / `нет` / `не нужно` (смысла нет для локального приложения Claude+Codex). Колонка заполняется по мере реализации.

## Каркас окна настроек

- Слева: поиск (`Search`, горячая клавиша `/`), кнопки назад/вперёд по истории разделов, список разделов, затем заголовок «Plugins» и разделы плагинов.
- Поиск ищет по названию, описанию и синонимам (например «new thread», «always allow», «deep links», «screen share», «hide models», «feature flags», «cpu profile»).
- Внизу сайдбара: «This device» (настройки этого устройства).
- Контент: заголовок «Settings», карточки с группами, у каждой строки название, пояснение и контрол справа (переключатель, выпадающий список, кнопка).
- Страницы машин/проектов открываются подстраницей с кнопкой «назад».

## Основные разделы

### General

**Threads & editing**
| Настройка | Описание | Контрол | По умолч. |
| --- | --- | --- | --- |
| Navigate to threads on creation | Переходить в новый тред сразу после создания | переключатель | вкл |
| Default thread followup behavior | Что делает Enter в поле, пока тред работает | выбор: Queue / Steer | Steer |
| Thread archive confirmation | Спрашивать перед архивацией треда с неархивными дочерними | переключатель | вкл |
| Show messages from before a context clear | Старые сообщения остаются видны, агент их не видит | переключатель | выкл |
| Resume interrupted threads after a restart | После обновления, сбоя или перезапуска продолжить прерванные треды и сообщить агенту, что оборвалось; очередь уходит после | переключатель | выкл |
| Summarize shell commands | Короткие сводки для команд чтения/листинга/поиска; выкл — показывать текст команды с раскрытием вывода | переключатель | вкл |
| Setup guide | Пройти подключение агента, проектов, плагинов и устройств заново | кнопка «Show setup guide» | — |

Queue: Enter добавляет сообщение в очередь и оно уходит, когда агент остановится; Ctrl/Cmd+Enter направляет (steer) текущий ход. Steer: наоборот.

**Links**
| Настройка | Описание | По умолч. |
| --- | --- | --- |
| Open links in the in-app browser | Открывать веб-ссылки внутри bb | вкл |
| Rewrite localhost links | Переписывать `http://localhost:3000/` на хост/IP, по которому открыт bb (`http://127.0.0.1:3000/`) | вкл |
| App links | Спрашивать перед открытием ссылок вида `linear://` в другом приложении; одобрения хранятся на устройстве, не синхронизируются; список с удалением (корзина) | — |

**New branch prefix**: префикс имени ветки для новых тредов (пример `fix-login-flow-thr_ab12cd34ef`, поле «No prefix»), валидируется схемой.

**Terminals**
- Copy on select: автоматически копировать выделенный текст терминала и показывать уведомление.

**Git**: раздел настроек Git (префикс ветки и прочее, см. выше).

**Privacy & diagnostics**
- Streamer mode: скрывает кастомные модели из `config.json` во всех выборах моделей (для демонстрации экрана).
- Share anonymous usage data: анонимная телеметрия, выключение действует сразу.
- Show diagnostic events: показывать разбор окружения провайдера и необработанные события.

### Providers
- Список провайдеров: включить/выключить, «сделать по умолчанию», перетаскивание для порядка в выборах. Недоступные провайдеры показаны отдельно.
- Меню провайдера: Enable/Disable, Make default, Collapse finished <провайдер> turns (сворачивать завершённые ходы).
- Allow faster service tiers: выкл — всегда стандартный тариф обслуживания для всех новых ходов, включая очередь и автоматизации.
- Release idle agent sessions: останавливать простаивающих агентов через N минут (опции списком, проверка раз в 5 минут), история треда сохраняется.
- Настройки каждого провайдера выводятся из его плагина (см. «Плагины»).

### AI services
Выбор сервиса для задач: Thread titles (ветки следуют названию; выкл — заголовок из начала промпта), Commit messages (выкл — «bb: automated commit»), Voice input (выкл — прячет микрофон). Режимы: Automatic (предпочитает bb cloud, затем другие), Off, конкретный сервис. Кнопка проверки (test) и сообщение об ошибке теста.

### Appearance
- Theme: System / Light / Dark.
- Palette: Default, Red, Orange, Yellow, Green, Teal, Blue, Purple, Pink.
- Favicon color: красить вкладки браузера, чтобы различать инстансы.
- Fade inactive splits: затемнять неактивные панели.
- Navigation (рендерер навигации сайдбара: New thread, Plugins, Skills, страницы плагинов).
- Sidebar thread list (какой плагин рисует список тредов).
- Source code / Diffs / Composer: выбор рендерера (Automatic, встроенный bb, конкретный плагин на устройстве).
- Sidebar footer: набор и порядок элементов подвала, перетаскивание, переключатели видимости.

### Keyboard
- Show keyboard hints when holding CMD / Control (бейджи с горячими клавишами при удержании).
- Поиск по сочетаниям («Search shortcuts»).
- Список сочетаний по группам: Web, Desktop, Plugin commands, Search results; клик по сочетанию и нажатие новых клавиш переназначает; изменения синхронизируются между окнами bb.

### Browser
- Browsers: импорт залогиненных сессий из браузера на этой машине в браузер bb, чтобы превью и вкладки агента открывались авторизованными; кнопки добавления/информации.

### Files
- File preferences: Directory default и File default (локальное приложение по умолчанию для папок/файлов), Local editor integration.
- File openers: автоматически подбирать плагины или выбрать просмотрщик для каждого типа файла, «Default opener for .ext»; правый клик по ссылке на файл даёт разовый выбор.

### Projects
- Список проектов: переименование, удаление проекта (необратимо), смена папки, перетаскивание порядка.
- Страница проекта: Project information (Git remote, Project ID, Created), Checkouts (Change folder, Remove checkout, Remove source), Thread defaults (Provider, Model, Permission mode, Reasoning), Danger zone.
- Environment variables по проектам (см. ниже).

### Machines
- Список машин, добавление (AddMachineDialog), переименование.
- Страница машины: Machine information, Provider CLIs (Installed / Updates), Projects, Permission limit, Old server copy, Danger zone.

### Mobile
- Accessing bb from your phone: iOS через TestFlight, Android через APK (версия, проверка новой сборки, «Download Android APK»), ссылки на скачивание.

### Environment variables
- Scope: All projects или конкретный проект. Поля KEY / значение (многострочный dotenv, например `DATABASE_URL=postgres://…`). Глобальные доступны процессам bb на всех машинах, проектные перекрывают их. Значения секретов скрыты.

### Updates
- Update now, Skip this version, перезапуск и обновление автоматически (проверка раз в час, ставит, когда 15 минут нет работающих тредов).
- Provider CLIs: обновления CLI по машинам.
- Plugin updates: список обновлений плагинов, обновление по одному или все сразу, счётчик в сайдбаре.
- bb CLI и bb CLI skills: установка CLI для использования вне bb и навыков на машинах.
- Ссылки: release notes.

### Installed plugins / Plugin marketplaces
- Установленные: включить/выключить, версии, диапазон обновления, конфигурация, «Unavailable plugin».
- Маркетплейсы: добавление каталога (валидирует и кэширует, ничего не ставит и не запускает), удаление (установленные плагины остаются прямыми установками), обновление каталога.

### Experiments
Описание: «Early features that are off by default. Opt in to try them.»
- Early adopter (Become an early adopter): получать новые эксперименты раньше.
- Plugin updates (список и счётчик обновлений плагинов).
- Faster styles inside plugins.
- Server performance diagnostics: CPU-профили и подробные логи при запуске сервера с `--perf-diagnostics`.
- Lower agent CPU priority: низкий приоритет процессов агентов, скриптов и сборок; терминалы не затрагиваются.
- Compact before resuming expired sessions: при ≥100k токенов и истёкшем prompt-кэше предлагать сжатие перед отправкой.
- Keep machines connected through network drops: переподключение без потери терминалов при обрыве меньше 30 секунд.
- Server move: перенос сервера на другую машину, экспорт/импорт данных.
- Skip notifications for the thread you're viewing.
- Thread context card: карточка с изменениями, PR, родительскими и дочерними тредами справа вверху панели треда.
- Background database checkpoints.

### Community
- Discord (поддержка, отзывы, анонсы) и GitHub (код, issues, релизы).

### Archived threads
Вкладки All threads / Threads / Child threads, поиск «Search archived threads…», разархивация/удаление.

### Voice Input
- Microphone: выбор предпочитаемого микрофона, обновление списка, проверка доступа, предупреждение если выбранный отключён.

## Разделы плагинов (меню «Plugins»)

| Плагин | Настройки |
| --- | --- |
| ACP providers | Реестр ACP-агентов (Cursor, opencode, omp…), поиск агентов, добавление/удаление/обновление, Custom agents; модель выбирается самим агентом |
| Ask User Question | Интерактивные вопросы агента с вариантами и вводом своего ответа |
| bb account | Вход в getbb.app (ссылка + код XXXX–XXXX, `--code`), выход, это устройство/сервер |
| bb connect | Remote access (доступ по `https://<handle>.getbb.app`), Pairing code, Mobile pairing code, Tell agents about remote access, Use a private address; публикация портов |
| BB guide | Справка и руководства по главам |
| Claude Code provider | Claude Code memory, Disable provider subagents, Disable Workflow tool, Disable 1M context, Claude in Chrome, Claude Artifacts, Claude Code sandbox, Approvals in Full Access, Command descriptions, уровни рассуждения (Low…Max, Extra High с оркестрацией), Fast на поддерживаемых Opus |
| Codex provider | Codex memory, Disable provider subagents, Spend control, программа Daybreak, уровни рассуждения (включая Max с делегированием) |
| Concurrency limit | Общий лимит одновременных тредов и лимит на машину; автоматический предел = число процессоров; очередь удерживает новые ходы |
| Custom instructions | Дополнительные инструкции всем агентам на хосте (добавляются к инструкциям bb) |
| Git | Статус, изменённые файлы, вкладка Diff (All/Committed/Uncommitted, фильтр файлов, merge base, ветки) |
| GitHub PR Status | Show pull request above the composer; Mark ready, Draft, Merge (Squash / Rebase / Merge) |
| Keep Awake | Не давать хостам macOS/Windows засыпать пока работает bb; выбор хостов |
| Memory | Независимая от провайдера память: глобальная и проектная, теги, закрепление, версии, поиск |
| Provider retry | Автоповтор при временных ошибках и по сбросу лимитов; Maximum automatic wait |
| Provider usage | All accounts; карточка лимитов в сайдбаре (5h, 7d, plan usage, on-demand spend) |
| Push notifications | Mobile / Web / Desktop notifications, Default notifications (Needs input / All), Child thread notifications, Expo push relay URL, уровень на тред |
| Workflows | Maximum active runs (1–32), Per-run agent concurrency (1–64), Maximum agent calls (1–1000), Total run timeout, Retention days, Maximum notification bytes |
| Storage & retention | Clean up (orphans, leftover worktrees, external worktrees, dev instances), Machine storage, Automatic retention: Archive inactive threads / Delete archived threads после срока |
| Thread list | Organization (By project / By machine), Sort by (Updated at / Created at), секции, скрытые группы, Customize list/actions |
| Prompt library | Поиск прошлых промптов, избранное, названия |
| Automations, Scheduled send, Secrets, MCP, Browser automation, Docs, Tasks, Side chat, Inline vis, Theme preview, Provider Pi | Отдельные страницы плагинов |

## План реализации в Mecode

Приоритет: то, что имеет смысл для локального десктопа с Claude и Codex.

1. General: Navigate on creation, followup (Queue/Steer), archive confirmation, summarize shell commands, setup guide.
2. Links: in-app browser, rewrite localhost, App links.
3. Branch prefix, Terminals copy on select (если есть терминал).
4. Privacy: Streamer mode, диагностические события.
5. Providers: включение, порядок, провайдер по умолчанию, fast tier, простой сессий.
6. Appearance: Theme System/Light/Dark, Palette, Favicon color, Fade inactive splits.
7. Keyboard: подсказки при удержании Ctrl, переназначение сочетаний.
8. Experiments: набор флагов.
9. Провайдеры: Claude Code (память, субагенты, 1M, sandbox, approvals, описания команд), Codex (память, субагенты).
10. Retention, push-уведомления по уровням, Keep Awake, usage.

## Что сделано в Mecode (на 20.11.2026)

Файлы: `desktop/ui/settings-bb.js` (строки в стиле bb), `settings.js`, `settings.css`.

Реализовано и работает:
- General: переход в чат при создании, показ действий инструментов, кнопка справки, адресат нового чата, предел ответов агентов, режим стримера (скрывает почту в лимитах).
- Appearance: режим Системный/Светлый/Тёмный, фон тёмного режима, палитра из 9 цветов, размер текста, цвет значка вкладки, затенение неактивных панелей.
- Keyboard: клавиша отправки, включение сочетаний, подсказки при удержании Ctrl, список сочетаний с поиском.
- Providers: переключатель быстрого режима (скрывает Fast в выборе модели), модель и разрешения по умолчанию.
- Experiments: список флагов.

Сохранены как настройки, но поведения пока нет (в Mecode нет самой функции):
- Ссылки: «во встроенном браузере» и «переписывать localhost».
- Карточка контекста чата.

Не сделано, потому что в Mecode нет основы для этого:
- Followup Queue/Steer (в Mecode отправка заблокирована, пока агент отвечает), подтверждение архивации (архива нет), возобновление прерванных тредов, префикс ветки, копирование из терминала (терминала нет).
- Переназначение горячих клавиш, импорт сессий браузера, управление провайдерами (вкл/выкл, порядок), освобождение простаивающих сессий.
- Раздел Archived threads, Voice Input, Storage & retention, Push по уровням, Plugins-страницы Claude Code и Codex (память, субагенты, 1M контекст, sandbox).

## Сверка с живым bb (20.11.2026, bb 0.50.1, веб-интерфейс на 127.0.0.1:38886)

Все страницы `/settings/*` открыты и прочитаны вместе с состоянием переключателей. Исправления к тому, что написано выше:

**Ошибки в первой версии**
- Palette не набор акцентных цветов, а именованные схемы: Default, Nord, Dracula, Solarized, Gruvbox, Catppuccin, свои (big-text), «+ Create» (создать по описанию). Красный…розовый — это варианты Favicon color (Default + 9 цветов).
- Spend control у Codex и «Daybreak» на странице Codex не видны (только Codex memory и Disable provider subagents).
- Open links in the in-app browser есть только в десктопном bb, в веб-версии строки нет.
- Раздел Browser в вебе: «Only available in the BB desktop app.»
- «Storage & retention», «Archived threads» в навигации настроек не отдельными пунктами.

**Значения по умолчанию (прочитаны с экрана)**
- General: Navigate on creation вкл; Followup = Steer; Archive confirmation вкл; Show messages before context clear выкл; Resume interrupted выкл; Summarize shell commands вкл; Rewrite localhost вкл; Copy on select вкл; Streamer mode выкл; Share anonymous usage data вкл; Show diagnostic events вкл.
- Providers: порядок Codex, Claude Code (Default), Pi, Cursor, Claude Agent, Hermes Agent, opencode (Disabled); Allow faster service tiers вкл; Release idle agent sessions = 30 minutes; Collapse finished turns: Codex вкл, Claude Code вкл, Pi выкл, Cursor выкл, Claude Agent вкл, Hermes Agent вкл.
- Appearance: Theme = System; Palette (список выше); Favicon color = Default; Fade inactive splits вкл; Navigation = Rail (built-in); Sidebar thread list = Automatic; Composer = Automatic; Sidebar footer: Mobile apps вкл, Provider usage вкл, Report a bug выкл.
- Experiments: Early adopter выкл; Lower agent CPU priority выкл; Compact before resuming expired sessions вкл; Faster styles inside plugins выкл; Server move выкл; Plugin updates выкл; Keep machines connected выкл; Skip notifications for the thread you're viewing выкл; Thread context card вкл; Background database checkpoints выкл.
- Files: Directory default = VS Code, File default = VS Code.
- Updates: Server версия, ссылка Changelog, «Restart and update bb automatically», Provider CLIs («Checking for updates…», «Show machines»).
- Ask User Question: Question timeout = 30 minutes. Provider retry: Maximum automatic wait = 6 hours.
- Concurrency limit: Overall limit (пусто = без лимита, 0 = пауза), Host limits (Auto = один тред на процессор, MAIN 12 processors).
- Git (плагин): Show Git changes above the composer; Show Commit button. GitHub PR Status: Show pull request above the composer.
- BB guide: Send BB introduction; Enable bundled skills (BB CLI, Plugin authoring, Skill creator, Plugin submission).
- bb account: Handle, This server, Sign out. bb connect: Remote access, Tell agents about remote access, адрес с Copy/Open, SHARED PORTS (Expose a port).
- Claude Code provider: 9 переключателей (Claude Code memory, Disable provider subagents, Disable Workflow tool, Disable 1M context, Claude in Chrome, Claude Artifacts, Claude Code sandbox, Approvals in Full Access, Command descriptions).
- Keep Awake: «Prevent idle sleep» (по хостам). Memory: список памяти. Workflows: 6 числовых полей. Push notifications: «This browser» + Allow notifications.
- Plugin marketplaces: BB Official (путь к builtin-plugins, 48 плагинов), BB Community (https://getbb.app/marketplace/v2/marketplace.json, 640 плагинов), поле Add.
- ACP providers: Custom agents (JSON), Agent registry с кнопками Add/Remove/Refresh и пометками Manual install / Built in.

**Клавиатура** (`/settings/keyboard`): отдельные действия с раздельными сочетаниями для Web и Desktop, кнопка «Reset all», группы Threads, Window and layout, Workspace, Composer and models, Browser, Questions, Plugin commands. Основные: New thread Ctrl+N (Desktop) / Ctrl+Shift+O, Search threads Ctrl+K, Quick palette Ctrl+Shift+P, Settings Ctrl+, , Toggle sidebar Ctrl+\, Toggle panel Ctrl+J, New panel tab Ctrl+T, Close panel tab Ctrl+W, Quick open file Ctrl+P, Open terminal Ctrl+Shift+Enter, Focus composer Ctrl+Shift+C, Toggle model picker Ctrl+Shift+M, смена модели Alt+M, провайдера Alt+P, рассуждения Alt+T (с Shift назад), Back Ctrl+[ / Forward Ctrl+], Back to app Escape, ответы на вопросы 1–9, Ctrl+Enter отправить ответ, Ctrl+. отмена.

## Реализовано во второй итерации

- Palette: Nord, Dracula, Solarized, Gruvbox, Catppuccin (тёмная тема); Favicon color отдельным списком из 9 цветов.
- Collapse finished turns: переключатели для Claude и Codex (скрывают строки действий агента).
- Ссылки из чата: больше не уводят окно приложения; открываются в браузере системы, localhost переписывается на адрес открытия, если чат открыт не локально.
- Убраны переключатели без реальной функции (карточка контекста, «во встроенном браузере»).

## Третья итерация

- Enter, пока агент отвечает: Очередь / Перенаправить (Ctrl+Enter инвертирует). По умолчанию «Очередь», отличается от Steer в bb.
- Страницы провайдеров Claude Code и Codex: память, субагенты, Workflow, 1M контекст, Chrome (Claude); память, субагенты (Codex). Реально меняют аргументы и окружение CLI. Выключенные состояния передаются явно (`features.memories=false`, `--no-chrome`).
- «Разрешить ускорение Codex»: выключение применяется на сервере (`codex_disable_fast`).
- Архив чатов: PUT `/api/rooms/{id}/archive`, кнопка в меню чата, список «Показать архив», подтверждение при неархивных дочерних чатах (`archiveConfirm`).
- Сводки команд: «Чтение: файл», «Поиск: …», «Список файлов: …»; выключение показывает текст команды.
- Проверка Codex (`codex exec`, только чтение): замечания учтены, кроме Steer на уровне сервера (остановка всех агентов чата).

Остаётся: Sandbox и Approvals in Full Access для Claude, включение/отключение провайдеров, восстановление прерванных ходов, показ истории до очистки контекста, переназначение клавиш, переменные среды по проектам, лимит по машине, Artifacts и Command descriptions, хранение и очистка, уведомления по уровням.

## Четвёртая итерация (после второй проверки Codex)

Исправлено:
- Сохранение настроек атомарное: `PATCH /api/settings` сливает только переданные поля под одной блокировкой (`Hub::patch_preferences`), клиент отправляет только изменённые ключи.
- Ссылки в ответах агентов кликабельны (span с `data-href`), открываются в браузере системы.
- Enter-инверсия действует только на одну отправку, учитывает Cmd.
- Архив: пустой архивный чат не переиспользуется, после удаления выбирается чат из текущего режима списка, поиск по сообщениям фильтруется по режиму «архив/чаты», веб-чат не показывает архивные.
- Fast синхронизируется с сервером при старте.
- Светлая тема: цвета ошибок, кода, аватаров и пункта удаления.
- Тесты: слияние настроек, миграция файла без provider_options, архив с перезапуском (25 тестов ядра).

Известно и не исправлено (из отчёта Codex):
- Steer останавливает всех агентов чата и идёт двумя запросами (нужна серверная операция).
- Курсор истории продвигается до старта CLI: при сбое запуска сообщение не попадёт в повторный ход (поведение до этих правок).
- Fast: выключение только перестаёт добавлять `priority`, явного стандартного тарифа нет.
- Сводки не понимают `Bash: …` и составные команды.
- Палитры не имеют светлых вариантов.

## Пятая итерация

- Завершённые ходы сворачиваются (по умолчанию вкл, как в bb): скрываются строки действий, за которыми уже есть ответ агента; действия текущего хода видны.
- Сводки команд понимают `Bash:` и не трогают составные команды (`&&`, `|`, `;`).
- Светлые варианты палитр Nord, Dracula, Solarized, Gruvbox, Catppuccin.
- Курсор истории возвращается, если CLI не запустился или упал до ответа: сообщение войдёт в следующий ход. Тест `failed_cli_launch_keeps_message_for_next_turn`.
- Steer одной серверной операцией: `steer: true` в запросе отправки останавливает только адресованных агентов и заменяет их ожидающие ходы; второй агент не затрагивается. Тест `steer_replaces_only_targeted_agents_waiting_turn`.
- Горячие клавиши переназначаются (Настройки, Поиск чатов, Новый чат, Список чатов, Панель контекста); запись по клику, Escape отмена, Backspace снимает, конфликты отклоняются, «Сбросить» и «Сбросить все».
- Claude Code: «Песочница» (`--settings {"sandbox":…}` в режимах «Разрешать правки» и «Авто»; работает на macOS, Linux, WSL2) и «Описания команд» (вторая строка активности Bash хранит описание, заголовком служит оно).
- Переменные среды: общие и по проектам (по папке чата), значения никогда не возвращаются клиенту, правка по одной переменной через `PUT /api/settings/environment`, значения подставляются в процессы Claude и Codex.

Не сделано: явный стандартный тариф Fast (нет проверенного значения параметра), Claude Artifacts, Approvals in Full Access (в `-p` режиме подтверждения невозможны), включение и отключение провайдеров, восстановление прерванных ходов, retention, push по уровням.

## Шестая итерация

- Возобновление прерванных ходов: `Room.in_flight` хранит агентов с идущим ходом; при запуске `recover_interrupted` либо ставит их в очередь с системным сообщением («Работа была прервана… Продолжи»), либо только сообщает о прерывании. Настройка «Возобновлять прерванные чаты после перезапуска» (по умолчанию выкл, как в bb).
- Хранилище и очистка: «Архивировать неактивные чаты» и «Удалять архивные чаты» (7–365 дней, по умолчанию никогда), проверка раз в час, чаты сценариев и с работающим агентом не затрагиваются; удаление безвозвратное и просит подтверждение при включении.
- Провайдеры: переключатель «включён» у Claude и Codex. Отключённый не получает ходов (ни от пользователя, ни от другого агента), скрыт в выборе адресата, модели и упоминаниях; отключить обоих нельзя; при отключении агента по умолчанию адресатом становится другой.
- 32 теста ядра.

Остаётся: явный стандартный тариф Fast, Claude Artifacts, Approvals in Full Access, push-уведомления по уровням, освобождение простаивающих сессий.

## Седьмая итерация (после третьей проверки Codex)

Исправлено: автоочистка принимает решение и действует под одним замком (и не удаляет чат с сообщениями после архивации); восстановление прерванных ходов в desktop выполняется внутри среды Tokio (раньше могло паниковать); событие `Context` больше не считается «агент принял запрос»; ходы отключённых агентов убираются из очереди, не принимаются сценарием и не восстанавливаются; PUT настроек и правка переменных среды не гонятся; горячие клавиши: зарезервированы Ctrl+C/V/X/A/Z/Y/W/R, Ctrl+Enter и др., сеанс записи закрывается при закрытии настроек, сброс не создаёт дубликат. 33 теста.

Известные ограничения (не исправлено):
- Desktop и отдельный сервер по умолчанию делят одну папку данных без межпроцессной блокировки: два экземпляра могут ложно «восстановить» ход друг друга.
- Если CLI напечатает значение переменной среды, оно попадёт в историю чата (значения маскируются только в ответах настроек).
- Сравнение путей проектов в переменных среды строковое (без канонизации).
- Песочница Claude Code может не действовать на нативном Windows.
- После падения посреди ответа возможен частично сохранённый ответ; повторный ход получает прежний курсор только при сбое до ответа.

## Восьмая итерация

Исправлено из списка ограничений:
- Папка данных блокируется файлом `mecode.lock`: второй экземпляр (desktop и отдельный сервер) получает ясную ошибку «Mecode уже запущен с этой папкой данных» и не может ложно «восстановить» чужой ход или удалить чат.
- Значения переменных среды маскируются (`•••`) в ответах агентов, строках действий, ошибках и потоковом наборе до записи в историю.
- Пути проектов в переменных среды сравниваются после нормализации (`\?\`, слэши, регистр, хвостовой слэш); соседняя папка с общим префиксом не совпадает.
- Ожидание stderr после выхода CLI ограничено 3 секундами (слот больше не залипает).
- 35 тестов ядра.

Остаётся: песочница Claude Code на нативном Windows, частично сохранённый ответ при падении посреди хода, явный стандартный тариф Fast, Claude Artifacts, push по уровням, освобождение простаивающих сессий.

## Девятая итерация: горячие клавиши как в bb

По скриншотам `/settings/keyboard` из bb: заголовок со «Сбросить все», карточка с переключателями, поиск сочетаний, группы с заголовками, у каждого действия название, пояснение, «По умолчанию: …», поле сочетания (клик и ввод), кнопка «снять» (×) и кнопка «вернуть по умолчанию» (↻), надпись «Не назначено».

Группы и действия Mecode:
- Чаты: новый чат (Ctrl+N), поиск (Ctrl+K), переименовать, архивировать, предыдущий и следующий чат (Ctrl+Shift+[ и ]), открыть чат 1–9 (Ctrl+1…9).
- Окно и панели: настройки (Ctrl+,), список чатов (Ctrl+\), панель контекста (Ctrl+J), остановить агентов.
- Поле ввода и модели: поле ввода (Ctrl+Shift+C), выбор модели (Ctrl+Shift+M), следующая и предыдущая модель (Alt+M, Alt+Shift+M), провайдер (Alt+P, Alt+Shift+P), уровень рассуждения (Alt+T, Alt+Shift+T).

Сочетания определяются по физической клавише (`event.code`), поэтому работают на русской раскладке. Зарезервированы Ctrl+C/V/X/A/Z/Y/W/R, Ctrl+Enter и др. Конфликты отклоняются.

Не перенесено из bb: сочетания Web/Desktop раздельно (в Mecode одно значение), Monaco и плагинные команды, фокус панелей, терминал, вкладки панели, ответы на вопросы 1–9.

Группа «Настройки и проверка» (для быстрой проверки интерфейса): Ctrl+Alt+1…9 открывают разделы настроек напрямую (Основные, Провайдеры, Внешний вид, Клавиатура, Переменные среды, Хранилище и очистка, Провайдер Claude Code, Провайдер Codex, Экспериментальные функции), Ctrl+Alt+] и Ctrl+Alt+[ листают разделы, Ctrl+Alt+L обновляет лимиты, Ctrl+Alt+A переключает список и архив чатов.
Ограничение проверки: `agent-desktop press` не доставляет клавиши в окно Mecode («no verified keyboard focus»), поэтому сочетания проверяются руками.

## Основа Mecode, порция 1

- Очистка контекста: `POST /api/rooms/{id}/clear-context`, сообщение `kind: "clear"`, сессии CLI и счётчики контекста сбрасываются, курсоры агентов уходят на границу; нельзя во время хода и в чатах сценариев. В интерфейсе: «Очистить контекст» в меню чата, команда `/clear` в поле ввода, действие горячих клавиш. Настройка «Показывать сообщения до очистки контекста» (по умолчанию выкл, как в bb) прячет старую историю за границей.
- Уведомления рабочего стола: уровни «Выключены / Только когда нужен ответ / Все завершённые ходы», срабатывают, когда окно не в фокусе, клик открывает чат; страница «Уведомления» с проверкой. Работает через Notification API окна (разрешение запрашивается при включении).
- 36 тестов ядра.

## Встроенный терминал Mecode

В настольном приложении кнопка «Терминал» в правой панели или Ctrl+Shift+Enter открывает оболочку в рабочей папке выбранного чата. В Windows используется PowerShell через ConPTY. При переключении чатов открытая сессия сохраняется. После выхода из оболочки Enter запускает новую сессию. Одновременно можно держать до восьми оболочек.

В разделе «Основные» доступны копирование текста при выделении и размер шрифта терминала. Сочетание для открытия терминала меняется в разделе «Клавиатура».

## Отдельная ветка Git для чата

В меню чата команда «Новый чат в отдельной ветке Git» создаёт рабочее дерево от текущего коммита. Та же команда доступна по кнопке «+» в строке «Окружение». Новый чат наследует агентов и адресата исходного чата. Переход в него управляется настройкой «Переходить в чат при создании».

В разделе «Git» можно сохранить префикс имени ветки. Изначально используется `mecode/`. Пустое поле оставляет только автоматически сгенерированную часть. Git проверяет формат при сохранении. Для создания дерева нужен репозиторий с коммитом.
