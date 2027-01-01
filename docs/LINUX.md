# Mecode для Linux

Тот же Mecode, что в Windows: чаты, доска, режимы, диктовка, управление компьютером, вход с телефона и обновления. Программа — один файл, устанавливать её не нужно.

| Компьютер | Какой файл скачать |
|---|---|
| Обычный ПК или ноутбук (x86_64) | `Mecode_0.15.4_x86_64.AppImage` |
| Компьютер на ARM (aarch64) | `Mecode_0.15.4_aarch64.AppImage` |
| Сервер без экрана | `mecode-server-0.15.4-x86_64` или `mecode-server-0.15.4-aarch64` |

Какой у вас компьютер, покажет `uname -m`. Файлы лежат в [релизах](https://github.com/Durruz/mecode/releases/latest).

Перед каждым выпуском окно проверяется на Ubuntu 22.04 и 24.04, Debian 12 и Fedora, а на ARM — на Ubuntu 24.04: чат с агентом, доска, диктовка и вход с телефона. На других системах нужны glibc 2.35 или новее и GTK 3.

## Запуск окна

Разрешите запуск файла в его свойствах или в терминале и откройте его:

```sh
chmod +x Mecode_0.15.4_x86_64.AppImage
./Mecode_0.15.4_x86_64.AppImage
```

Если система пишет, что нет FUSE, добавьте `--appimage-extract-and-run`.

Движок окна WebKitGTK лежит внутри файла. Остальные библиотеки Mecode берёт из системы, а каких нет — из своего запаса. Если не хватает glibc или GTK 3, вместо окна откроется упрощённая веб-версия. Открыть её нарочно можно с `--browser`.

На рабочем столе обычно уже есть всё нужное. На минимальной Ubuntu или Debian поставьте:

```sh
sudo apt install ca-certificates libgtk-3-0 libgl1 libegl1 libgbm1 libsecret-tools xdg-utils bubblewrap python3 xdg-dbus-proxy
```

## Чем Linux отличается

- **Агенты.** Мастер ставит Claude Code и Codex через `npm` в `~/.local`. Git, Node.js и другие программы он ставит через `apt`, `dnf` или `pacman` и спрашивает пароль администратора.
- **Ключи API** хранит связка ключей системы, например GNOME Keyring. Нужна программа `secret-tool`. Если связка закрыта, Mecode скажет об этом.
- **Диктовка.** Распознавание уже внутри, модель скачивается один раз. Микрофон открывается через GStreamer. Если Mecode его не видит, поставьте `gstreamer1.0-plugins-good` и `gstreamer1.0-pulseaudio`, в Fedora — `gstreamer1-plugins-good`. Диктовки Windows и Claude Desktop в Linux нет.
- **Управление компьютером** работает через agent-desktop. Ему нужна система не старше Ubuntu 24.04.
- **Обновления.** Кнопка версии скачивает новый AppImage, проверяет подпись и заменяет файл на месте. Папка с файлом должна быть доступна для записи. Отдельный сервер обновляйте вручную.
- **Нагрузка видеокарты** видна только у NVIDIA. Уведомления и запрет сна зависят от рабочего стола.
- **Code Mode** изолирует код через `bwrap`. Если система запрещает пользовательские пространства имён, запуск по умолчанию закрыт.
- **«Стоп»** завершает команду и всё, что она запустила в своей группе. Программа, которая создала свой сеанс, может остаться работать.

Данные лежат в `$XDG_CONFIG_HOME/mecode` или `~/.config/mecode`. Не открывайте один профиль в двух копиях Mecode. Для отдельного профиля добавьте `--data-dir "$HOME/.config/mecode-test"`.

## Сервер без экрана

```sh
chmod +x mecode-server-0.15.4-x86_64
./mecode-server-0.15.4-x86_64 --no-open --port 39899
```

Сервер слушает только `127.0.0.1` и печатает ссылку с временным ключом. Не пересылайте её и не публикуйте журнал запуска. С другого компьютера пробросьте порт: `ssh -L 39899:127.0.0.1:39899 user@host`. Остановить — Ctrl+C.

В сервере упрощённая страница: без доски, терминала и FreeHand.

## Сборка

Собирайте на Ubuntu 22.04: от её glibc зависит, где файл запустится. Нужен стабильный Rust через rustup.

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev \
    libssl-dev libayatana-appindicator3-dev librsvg2-dev musl-tools squashfs-tools curl python3 cmake
rustup target add "$(uname -m)-unknown-linux-musl"
sh build-linux.sh
(cd dist/linux && sha256sum -c SHA256SUMS)
```

Файлы появятся в `dist/linux`. Среду запуска AppImage и whisper.cpp скрипт скачивает сам и сверяет их SHA-256.

Проверка запуска и проверка окна, как на GitHub:

```sh
dbus-run-session -- xvfb-run -a sh linux/smoke.sh
dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' python3 linux/window_smoke.py
```

Вторая нажимает кнопки сама, поэтому ей нужны `webkit2gtk-driver`, `openbox`, `imagemagick`, `pulseaudio` и модули GStreamer. Снимки окна она кладёт в `dist/window`.
