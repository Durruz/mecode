# Mecode · ветка разработки 0.4.0

**Рабочая среда для программирования с ИИ на Windows.** Откройте папку проекта, обсудите задачу с Codex или Claude Code и проверьте изменения рядом с чатом. Можно работать с одним агентом или подключить несколько к одной переписке.

[![Скачать Mecode для Windows x64](https://img.shields.io/badge/Скачать_для_Windows_x64-0.3.5-176b49?style=for-the-badge)](https://github.com/Durruz/mecode/releases/download/v0.3.5/Mecode_0.3.5_x64-setup.exe)
[![Тесты](https://github.com/Durruz/mecode/actions/workflows/tests.yml/badge.svg?branch=release%2F0.4.0)](https://github.com/Durruz/mecode/actions/workflows/tests.yml)

[Все выпуски](https://github.com/Durruz/mecode/releases) · [Руководство](docs/USER-GUIDE.md) · [Тесты](#тесты) · [Сообщить об ошибке](https://github.com/Durruz/mecode/issues/new)

![Mecode в режиме Orbit: проекты, история и чат](docs/screenshots/orbit.png)

## Как скачать и запустить

1. **[Скачайте Mecode_0.3.5_x64-setup.exe](https://github.com/Durruz/mecode/releases/download/v0.3.5/Mecode_0.3.5_x64-setup.exe)** (6,1 МиБ). Кнопка **Code → Download ZIP** скачивает исходный код, а не приложение.
2. Проверьте файл по инструкции ниже и запустите установщик. Mecode появится в меню «Пуск». Для установки WebView2 может понадобиться интернет.
3. Установите и авторизуйте [Codex CLI](https://developers.openai.com/codex/cli/) или [Claude Code](https://code.claude.com/docs/en/overview). Достаточно одного. Установщик не включает агентов, подписки или ключи API.
4. В **Настройки → Провайдеры** проверьте доступность агента. Добавьте папку в **Проекты**, создайте чат и выберите адресата. Для первого запроса включите **Только чтение**.

> Попробуйте: «Посмотри структуру проекта и расскажи, как его запустить. Не меняй файлы».

<details>
<summary>Проверка загрузки в PowerShell</summary>

Установщик без цифровой подписи. В папке загрузки выполните:

```powershell
Get-FileHash .\Mecode_0.3.5_x64-setup.exe -Algorithm SHA256
```

Сравните результат с [SHA-256 из релиза](https://github.com/Durruz/mecode/releases/download/v0.3.5/Mecode_0.3.5_x64-setup.exe.sha256). При несовпадении не запускайте файл.
</details>

## Три варианта интерфейса

**Orbit** — чат с боковой панелью проектов и истории. **Studio** — рабочая область с панелью задач и изменений. **Paper** — переписки во вкладках.

| Studio | Paper |
|:---:|:---:|
| ![Studio](docs/screenshots/studio.png) | ![Paper](docs/screenshots/paper.png) |

**В разработке:** [0.4.0 — резервные копии, перенос проектов и оптимизация истории](https://github.com/Durruz/mecode/blob/release/0.4.0/docs/RELEASE-0.4.0.md). Эти функции не входят в установщик 0.3.5.

## Как это работает

- Агенты запускаются через установленные `claude` и `codex` CLI, с авторизацией соответствующего провайдера.
- Каждый агент ведёт свою сессию и в каждый ход получает новые сообщения чата с подписью автора.
- Напишите `@claude`, `@codex` или `@acp`, чтобы обратиться к конкретному агенту. `@all` вызывает всех включённых агентов. Без упоминания действует адресат, выбранный в чате.
- В Windows откройте **Настройки → Агенты**, чтобы подключить Claude Code к своему API. Укажите базовый URL шлюза Anthropic Messages и ключ Bearer, загрузите каталог и отметьте модели, которые хотите видеть в чате. Если API не отдаёт каталог, введите ID вручную. В чате выберите профиль в меню **Другие агенты** и переключайте модели кнопкой рядом с полем сообщения. У профиля своё упоминание и своя сессия. Ключ хранится в диспетчере учётных данных Windows.
- Чтобы подключить OpenCode или DeepSeek Harness, откройте **Настройки → ACP-агент** и добавьте профиль с именем, упоминанием, программой и аргументами. [Подключение и разрешения ACP](docs/BB-PARITY.md#внешний-acp-агент).
- Агент, упомянувший `@другого`, будит его. Подряд без вашего участия — не больше 8 ходов, потом пауза.
- В Windows чаты хранятся в `%APPDATA%\mecode`. В этой же папке `config.json` задаёт параметры запуска, а `preferences.json` хранит настройки ядра, которые вы меняете из приложения.

## Сборка из исходников

Для сборки из исходников нужен [Rust](https://rustup.rs). Для реального хода агента понадобится его установленный и авторизованный CLI.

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
- [Что реализовано и проверено](docs/HANDOFF.md)
- [Дорожная карта](docs/ROADMAP.md)
- [Технический план реализации](docs/IMPLEMENTATION.md)

## Безопасность

Агенты выполняют команды на вашем компьютере. Сервер слушает только `127.0.0.1` и отклоняет запросы
с посторонних сайтов. По умолчанию Claude работает в режиме `acceptEdits`, Codex — `workspace-write`
(режим записи в рабочей папке). Разрешения можно выбрать для каждого агента чата и сохранить по умолчанию для новых чатов. Внешний ACP-процесс запускается с правами пользователя ОС. [Режимы разрешений](docs/API.md#что-значат-разрешения).
