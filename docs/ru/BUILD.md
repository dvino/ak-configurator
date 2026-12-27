[English](../../BUILD.md)

# Сборка AK Configurator

Выполняйте команды из корня репозитория. Нужны Rust 1.97.0, Git и обновлённый Python 3.11 или новее с фильтрами распаковки tar. Сохраняйте `Cargo.lock`. Для параллельных сборок задайте разные `CARGO_TARGET_DIR` и измените пути в примерах. Клавиатура для сборки не нужна.

## Linux и macOS

В Linux нужны компиляторы C и C++, make, pkg-config, заголовки и библиотеки udev, GTK 3, D-Bus, XCB render/shape/xfixes, xkbcommon и OpenGL. Для светомузыки нужен пакет разработки клиента PulseAudio. Проверки X11 используют Xvfb, xdotool, утилиты XKB и отдельный сеанс D-Bus. В macOS нужны инструменты командной строки Xcode и соответствующая цель Rust. Матрица сборок находится в `.github/workflows/desktop-dev.yml`.

```sh
cargo +1.97.0 build --locked --release --features mcp
./target/release/ak-configurator --self-check
python3 scripts/test_mcp_production_metadata.py --binary target/release/ak-configurator
```

Аудиокомпонент собирается отдельно. Скрипт проверяет архивы зависимостей, собирает FFTW и iniparser, подключает системный захват звука. Тест подаёт сгенерированный PCM через именованный канал.

```sh
python3 scripts/build_cava_helper.py --output-dir target/audio-helper
python3 scripts/test_cava_helper.py --binary target/audio-helper/cava
mkdir -p target/release/audio
cp target/audio-helper/cava target/release/audio/cava
```

## Windows

Используйте MSVC x86_64 или ARM64, инструменты сборки C++ и Windows SDK. Сохраните параметры статической компоновки CRT из `.cargo/config.toml`. При сборке пакетов MSVC не переопределяйте их через переменные окружения Rust.

```powershell
cargo +1.97.0 build --locked --release --features mcp
.\target\release\ak-configurator.exe --self-check
python scripts/test_mcp_production_metadata.py --binary .\target\release\ak-configurator.exe
```

Для аудиокомпонента подготовьте закреплённую версию vcpkg, задайте `VCPKG_ROOT` и следуйте [инструкции по сборке](THIRD-PARTY-AUDIO.md). Поместите `cava.exe` в `target\release\audio` или передайте упаковщику путь к нему в исходном каталоге сборки. Сохраните рядом архив исходников зависимостей.

## Воспроизвести ответы по настройкам

Для этой дополнительной проверки на Linux нужны доверенная копия соответствующего кода `dvino/ak820` (`SOURCE`), каталог сборки beta.6 `main` с файлами IHX, MAP и MEM (`PROFILE`), исполняемый файл uCsim `s51` (`S51`) и путь для нового файла (`CAPTURE`). Скрипт использует код тестов из проекта клавиатуры. До и после запуска он сверяет хеши всех трёх файлов с данными редактора. Штатные тесты на Rust читают готовые ответы из репозитория.

```sh
python3 -B scripts/capture_ak820_settings.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51" --output "$CAPTURE"
cmp "$CAPTURE" tests/fixtures/ak820-beta6-vial-settings.json
```

Эмулятор C52 выполняет обработчик Raw HID для трёх тестовых наборов настроек. В каждом случае проверяются список параметров, десять чтений и десять запросов с неверным префиксом. Клавиатура и файлы восстановления не нужны. Команды записи не отправляются. Тест подключения на Rust воспроизводит полученные ответы. Остальные ответы при подключении даёт тестовая модель.

## Проверка и упаковка

- `--self-check` проверяет встроенные публичные данные beta.6 без окна, сети и USB. Ключ `--demo-ak820` открывает изолированный пример. Отдельная проверка окна `--runtime-smoke` требует графического рабочего стола.
- Компонент `mcp` добавляет [сервер stdio](MCP.md). Сборка Cargo по умолчанию его не включает. Вариант `mcp-mock` предназначен только для изолированных тестов. Распространять его нельзя.
- В изолированной тестовой учётной записи без устройств соберите исполняемый файл тестов командой `cargo +1.97.0 test --locked --features mcp-mock --bin ak-configurator --no-run`. В Linux для проверки отдельного сервера PulseAudio выполните `python3 scripts/test_ak820_lighting_pulse.py --runner ПУТЬ_К_ТЕСТАМ --binary target/audio-helper/cava`. Нужны `pulseaudio`, `pactl` и `pacat`. Скрипт проверки X11 и команды для MCP есть в сценарии сборки приложения.
- В Linux команда `python3 scripts/test_ak820_layout_dbus.py --runner "$runner"` проверяет имитацию раскладок KDE и GNOME с IBus и отсутствие источника в изолированных сеансах D-Bus. В переменной `runner` укажите путь к тестовому исполняемому файлу из предыдущего шага. Рабочий стол и клавиатура не нужны.
- Только на временных машинах Windows в GitHub Actions запускается `python scripts/test_ak820_layout_windows.py --binary target/release/ak-configurator.exe`. Проверка переключает язык в двух своих окнах и сверяет его с ответом MCP без записи. Система может сменить язык для всех приложений. Если нет нужной раскладки или окну не удалось получить фокус, в журнале будет отметка о неполной проверке. Несовпадение при устойчивом фокусе прерывает сборку.
- `scripts/package_ak820_candidate.py` собирает приложение, аудиокомпонент, лицензии, публичные данные, инструкции и контрольные суммы. Версия и платформа должны совпадать с результатом самопроверки. Образа для установки в пакете нет. См. [установку](INSTALL.md) и [результаты проверок](STATUS.md).

Унаследованные команды упаковки Entropy ссылаются на программу апстрима. Для этой ветки используйте скрипты AK Configurator.
