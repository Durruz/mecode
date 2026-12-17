# Mecode

**Чат с агентами, файлы проекта, Git и терминал в одном окне Windows.** Начните разбор проекта с Codex, передайте задачу Claude Code или FreeHand и проверьте результат рядом с перепиской.

[![Скачать Mecode 0.9.14 · Windows x64](https://img.shields.io/badge/Скачать_для_Windows_x64-0.9.14-176b49?style=for-the-badge)](https://github.com/Durruz/mecode/releases/download/v0.9.14/Mecode_0.9.14_x64-setup.exe)
[![Проверки main](https://github.com/Durruz/mecode/actions/workflows/tests.yml/badge.svg?branch=main)](https://github.com/Durruz/mecode/actions/workflows/tests.yml)

[Что нового в 0.9.14](docs/RELEASE-0.9.14.md) · [Руководство](docs/USER-GUIDE.md) · [Настройки](docs/SETTINGS.md) · [Все выпуски](https://github.com/Durruz/mecode/releases) · [Сообщить об ошибке](https://github.com/Durruz/mecode/issues/new)

**Mecode 0.9.14 · [Терминал агента](docs/RELEASE-0.9.14.md)** — прямо в чате видны три последних действия. Нажмите `>_` в карточке агента, чтобы посмотреть команды, вывод и ошибки в правой панели. Для собственных команд переключитесь на **Мой терминал**.

![Последние действия агента в чате](docs/screenshots/agent-progress.png)

**Mecode 0.9.1 · [Браузер проекта](docs/PREVIEW.md)** — выберите элемент локального сайта, примерьте стили и добавьте изменения в черновик. В чате видны [действия агентов](docs/RELEASE-0.8.6.md) и время работы.

**Mecode 0.8.5 · [Команда](docs/RELEASE-0.8.5.md)** — назначайте роли, проверяйте предложенный план и следите за выполнением на доске с ПК или телефона. Для параллельных задач доступны отдельные Git Worktree и просмотр изменений перед переносом в проект.

**В Mecode 0.8.1** · [Веб-чат для телефона и планшета](docs/RELEASE-0.8.1.md): QR-код, фотографии и файлы, права устройств и просмотр Git. В Windows откройте **Настройки → Компьютеры**. Нужна общая частная сеть с телефоном.

![Привязка телефона, отправка вложений и просмотр Git](docs/screenshots/mobile-0.8.1.png)

![Настройки Mecode в оформлении Orbit](docs/screenshots/settings.png)

## Первый запуск

1. Скачайте **[Mecode_0.9.14_x64-setup.exe](https://github.com/Durruz/mecode/releases/download/v0.9.14/Mecode_0.9.14_x64-setup.exe)**. Архив **Source code** содержит исходники. Проверьте файл и запустите его. Для установки WebView2 может понадобиться интернет.
2. В [мастере Windows](docs/RELEASE-0.6.0.md) выберите дизайн и инструменты. Все шаги можно пропустить. Если обновляетесь, сначала сделайте резервную копию важных данных и закройте Mecode.
3. Подключите одного агента из таблицы ниже. Выберите папку в **Проектах**, создайте чат и укажите адресата. Подписки и API-ключи в приложение не входят.

> Первый запрос для агента в режиме «Только чтение»: «Объясни структуру проекта, найди точку входа и подскажи, как запустить приложение. Файлы не меняй».

<details>
<summary>Проверить установщик в PowerShell</summary>

Установщик без цифровой подписи. В папке загрузки выполните:

```powershell
Get-FileHash .\Mecode_0.9.14_x64-setup.exe -Algorithm SHA256
```

Сравните строку `Hash` с [SHA-256 из выпуска](https://github.com/Durruz/mecode/releases/download/v0.9.14/Mecode_0.9.14_x64-setup.exe.sha256). При несовпадении не запускайте файл.
</details>

## Подключить агента

| Агент | Что нужно | Где настроить |
| --- | --- | --- |
| [Codex](https://developers.openai.com/codex/cli/) и [Claude Code](https://code.claude.com/docs/en/overview) | Установить нужный CLI и войти через терминал | **Провайдеры** → `@codex` или `@claude` |
| [FreeHand](docs/FREEHAND.md) | Ядро встроено. Нужны Python 3.10+, Git Bash и авторизация через ChatGPT или API. WSL не нужен | **Экспериментальные функции** → добавить профиль `@freehand` |
| Внешний ACP | Установленный агент с Agent Client Protocol | **ACP-агент** → команда, аргументы, имя и MCP |
| Claude Code со своим API | URL сервиса Anthropic Messages и ключ | **Подключения моделей** → **Добавить** → **Anthropic Messages** |
| OpenAI-совместимый API | Базовый URL Chat Completions, модель и ключ при необходимости | **Подключения моделей** → **Добавить** → **OpenAI Chat Completions** |

**FreeHand выполняет команды без песочницы.** Он работает только с полным доступом в доверенных проектах. Для каждого локального MCP-сервера нужно дать отдельное разрешение. Внешние ACP-процессы работают с правами вашего пользователя. [Режимы доступа](docs/API.md#что-значат-разрешения).

## Работа с проектом

- **Переписка.** Редактируйте запрос в новой ветке, закрепляйте модели и возвращайтесь к черновикам. [Ветки и вложения](docs/RELEASE-0.5.0.md).
- **Файлы.** Перетащите их в чат из Проводника. До 100 МиБ включительно сохраняется копия. Папки и файлы большего размера передаются по пути: агент работает с оригиналами.
- **Память.** Сохраните решение под сообщением, постройте карту проекта и проверьте, какие заметки попадут в следующий запрос. Передайте задачу другому агенту с историей или редактируемой сводкой. [Как это устроено](docs/RELEASE-0.7.0.md).
- **Проверка.** Откройте изменения Git, запустите локальный сервер, оставьте замечания и запросите правки в правой панели.
- **Оформление.** Выбирайте Mecode, Orbit, Studio или Paper. В настройках нажмите **Ctrl+F** для поиска раздела. В **Справке Mecode** есть ответы с переходами к параметрам.

![Справка с поиском в светлой теме Paper](docs/screenshots/guide.png)

Чаты и настройки Windows хранятся локально в `%APPDATA%\mecode`. При обращении к агенту запросы и выбранный контекст могут передаваться его провайдеру. Не публикуйте профиль, ключи и резервные копии с конфиденциальными данными.

## Сборка из исходников

Для сборки из исходников нужен [Rust](https://rustup.rs). Для реального хода агента настройте хотя бы одного из агентов выше. Для сборки под Windows требуются MSVC Build Tools, Windows SDK и WebView2.

```sh
# Десктопное приложение (Tauri)
cargo run --manifest-path desktop/Cargo.toml

# Или ядро с простой страницей в браузере
cargo run -p mecode-server
```

Сборка установщика под Windows с Node.js и npm из корня репозитория:

```powershell
.\build-windows.ps1
```

В десктопной версии кнопка **Настройки** открывает поиск разделов, параметры агентов и инструменты рабочей папки. [Список перенесённых функций bb и текущие ограничения](docs/BB-PARITY.md).

Для отдельного профиля задайте `--data-dir`, например `mecode.exe --data-dir D:\Mecode-Test`. Приложение хранит в этой папке чаты, настройки и профиль веб-представления.

Веб- и мобильная версии на паузе. Инструкции для существующего самостоятельного сервера сохранены в [SELF-HOST.md](docs/SELF-HOST.md).

## Устройство

| Папка | Что внутри |
|---|---|
| `crates/mecode-core` | Оркестратор чата, запуск агентов, разбор `@упоминаний`, хранение |
| `crates/mecode-server` | HTTP + WebSocket API (только 127.0.0.1), бинарник `mecode` |
| `desktop` | Tauri-приложение и интерфейс |
| `docs/API.md` | Контракт API между ядром и интерфейсом |
| `docs/ARCHITECTURE.md` | Как всё устроено: слои, хранение, ход агента, изоляция |

## Тесты

[GitHub Actions](https://github.com/Durruz/mecode/actions/workflows/tests.yml) проверяет интерфейс на Node.js 24, ядро, сервер и приложение на Windows, а также запускает Clippy. Проверки не требуют входа в аккаунт агента. Тесты с названиями `claude` и `anthropic` пропускаются. Это не проверка реальных ответов провайдеров или мастера установки.

Для запуска из корня проекта в PowerShell:

```powershell
node --test "desktop/tests-js/*.test.js"
cargo test --workspace --locked -- --skip claude --skip anthropic
cargo test --manifest-path desktop/Cargo.toml --locked -- --skip claude --skip anthropic
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo clippy --manifest-path desktop/Cargo.toml --locked --all-targets -- -D warnings
```

## Документация

- [Как работает Mecode](docs/ARCHITECTURE.md)
- [Как пользоваться функциями Mecode](docs/USER-GUIDE.md)
- [Справочник по всем разделам настроек](docs/SETTINGS.md)
- [Переносимые конфиги: экспорт, импорт, откат](docs/CONFIGS.md)
- [Графический конфиг и редактор](docs/UI-CONFIG.md)
- [Локальные плагины: формат и безопасность](docs/PLUGINS.md)
- [Экран «План → Изменения → Проверка»](docs/RUN-REVIEW.md)
- [Предпросмотр приложения](docs/PREVIEW.md)
- [Обзор задач и подготовка worktree](docs/TASKS.md)
- [Файлы проекта](docs/PROJECT-FILES.md)
- [Как собрать и проверить установщик](docs/WINDOWS-RELEASE.md)
- [Порт FreeHand и сторонние компоненты](docs/FREEHAND.md) · [Лицензия Microsoft MIT](desktop/freehand/LICENSE) · [Уведомления](desktop/freehand/THIRD_PARTY_NOTICES.md)
