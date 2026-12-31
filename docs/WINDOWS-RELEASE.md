# Сборка и проверка установщика Windows

В этой ветке собирается [**0.15.3**](RELEASE-0.15.3.md). По адресу `releases/latest` пока лежит [0.15.2](RELEASE-0.15.2.md). Идентификатор приложения остаётся `dev.mecode.desktop`, чтобы Windows видела обновление того же приложения.

## Сборка

Запустите `.\build-windows.ps1` из корня репозитория в PowerShell. Сценарий проверяет Rust и JavaScript, собирает NSIS, сверяет версии EXE и сохраняет установщик с SHA-256 в `dist/`. Для ручной сборки выполните команды ниже. Десктоп имеет отдельный Cargo workspace.

```powershell
cargo test --workspace --locked
cargo test --manifest-path desktop/Cargo.toml --locked
node --test "desktop/tests-js/*.test.js"
Set-Location desktop
npm.cmd exec --yes --package '@tauri-apps/cli@2.13.0' -- tauri build --bundles nsis -- --locked
```

Для сборки нужны Rust, Node.js, npm и инструменты сборки Windows, совместимые с Tauri. Если зависимости npm и Cargo уже закэшированы, используйте `--offline` отдельно для npm и Cargo. При изменении версии синхронно обновите `desktop/tauri.conf.json`, `desktop/Cargo.toml` и запись пакета `mecode` в `desktop/Cargo.lock`. Перед выпуском номер меняется ещё в обоих README, на кнопках `docs/download.svg` и `docs/download-en.svg` и на главных страницах сайта (ветка `gh-pages`).

## Подпись пакета обновления

На доверенном компьютере выпуска запустите `./build-windows.ps1 -SignUpdate`. Уже собранный в `dist/` пакет можно подписать отдельно командой `./sign-update.ps1`. Скрипт использует кэшированный CLI Tauri 2.13.0 и локальную копию закрытого ключа под защитой DPAPI текущего пользователя Windows. По умолчанию файлы `updater.dpapi` и `updater.key.pub` берутся из `%LOCALAPPDATA%\MecodeRelease`. Другую папку укажите в параметре `-KeyDirectory`. Ключ, созданный из приложения Codex, Windows хранит в `%LOCALAPPDATA%\Packages\OpenAI.Codex_<id>\LocalCache\Local\MecodeRelease`, и другие программы не видят его по обычному пути. Для отдельной системы сборки можно передать ключ и пароль в штатных переменных Tauri из защищённого хранилища. Закрытый ключ и его резервные копии должны оставаться вне репозитория и файлов выпуска.

Приложение проверяет подпись пакета и привязку к версии, используя открытый ключ из `desktop/tauri.conf.json`. Для проверки скрипт запускает `check_signed_release`. Пакет с другой версией или усечённый файл должны быть отклонены. Для подписи Authenticode требуется отдельный сертификат Windows.

## Порядок выпуска

Публикуйте, только когда на коммите выпуска зелёные все три проверки: Tests, Linux и Windows installer upgrade.

1. Поменяйте номер, напишите `docs/RELEASE-<версия>.md` и отправьте ветку `release/<версия>`. GitHub проверит её и соберёт файлы для Linux.
2. Соберите установщик: `./build-windows.ps1`. Прогоните на нём `run_windows.py` и `live_agents.py`.
3. Заберите образы Linux. Скопируйте [`.github/release/linux-files.yml`](../.github/release/linux-files.yml) в `.github/workflows/publish.yml` новой пустой ветки, впишите номер запуска Linux и отправьте её как `publish/<версия>`. Через минуту появится ветка `publish/linux-files` с частями AppImage и суммами. Склейте части (`cat Mecode_….part* > Mecode_….AppImage`), сверьте суммы и положите образы в `dist/`.
4. Подпишите всё разом: `./sign-update.ps1`. Скрипт впишет образы в `latest.json`, без них получится выпуск только для Windows.
5. Создайте черновик. В той же ветке `publish/<версия>` замените сценарий на [`draft.yml`](../.github/release/draft.yml), а в папку `files` положите установщик, все `.sig` и `.sha256`, `latest.json` и `notes.md` с текстом выпуска без заголовка. Сценарий сверит суммы и соберёт черновик из 12 файлов.
6. Сравните суммы на странице черновика со своими и нажмите **Publish release**.
7. Перемотайте `main`, удалите ветки `publish/*`, запустите `cargo test … verify_published_update -- --ignored` и сценарий **Windows update button**, соберите сайт (`node _src/build.mjs fresh` в ветке `gh-pages`).

Mecode читает каталог GitHub и загружает манифест именно выбранной версии. Не меняйте ключ между выпусками без предварительной подготовки перехода.

## Проверка окна

`python desktop/tests/run_windows.py` запускает все сценарии на собранной программе: по четыре сразу, на отдельном рабочем столе, поэтому окна не мешают работать. Нужны Python с `playwright==1.56.0`, Rust и WebView2, а сценарию `phone` ещё и Chromium: `python -m playwright install --no-shell chromium`. Журналы лежат в `target/window-tests`. Те же сценарии выполняет GitHub после каждой отправки в ветку `release/*`, шаг **Window scenarios**.

Проверка с локальной моделью запускается командой `python desktop/tests/run_windows.py runtime`. В `MECODE_TEST_LLAMA` укажите полный путь к llama-server.exe, в `MECODE_TEST_GGUF` — путь к файлу модели GGUF. Число слоёв на видеокарте задаёт `MECODE_TEST_GPU_LAYERS` (по умолчанию 24). Сценарий использует временный профиль и свободный локальный порт.

На GitHub сценарий `essentials` ещё и ставит недостающие программы через WinGet, это включает `MECODE_TEST_INSTALL=1`. Не задавайте эту переменную на своём компьютере: программы установятся по-настоящему.

Перед выпуском проверьте программу с настоящими агентами: `python desktop/tests/separate_desktop.py desktop/tests/live_agents.py`. Сценарий задаёт Claude и Codex короткий вопрос, проверяет `/btw`, `/compact` и «Стоп». Нужен вход в оба CLI, расходуется немного лимита.

## Артефакты и проверка

- Оптимизированное приложение находится в `desktop/target/release/mecode.exe`.
- Установщик x64 находится в `desktop/target/release/bundle/nsis/Mecode_<версия>_x64-setup.exe`. Он ставит приложение на текущего пользователя, регистрирует ярлык и обработчик ссылок для уведомлений и при необходимости загружает WebView2.
- Проверьте `ProductVersion` у установщика и у приложения. Для передачи конкретного файла вычислите SHA‑256 командой `Get-FileHash -Algorithm SHA256 <путь>`. Для подписанной поставки проверьте `Get-AuthenticodeSignature <путь>`.
- Запустите приложение с отдельной папкой `--data-dir`. Проверьте открытие окна, создание и повторное открытие чата, отмену и повторный запрос Codex. Для сравнения задержек используйте один и тот же локальный имитатор и одинаковые модель и effort.
- В отдельной среде Windows выполните чистую установку, затем обновление поверх предыдущей версии. Убедитесь, что сохраняются рабочие чаты, настройки и вложения. Проверьте ярлык, открытие чата по уведомлению и удаление приложения.

Откройте [отчёт о проверках](HANDOFF.md) перед распространением файла. Проверка приложения из `target/release` подтверждает работу бинарника. Установку через NSIS и обновление фиксируйте отдельными результатами.
