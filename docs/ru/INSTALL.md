[English](../INSTALL.md)

# Как скачать и запустить AK Configurator

Инструкция относится к переносной пробной версии **0.1.0-alpha.2-dev**. Локальные пакеты не подписаны и пока не опубликованы. На странице [Windows alpha.1](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-alpha.1) находится предыдущее приложение. Доступные сборки и фактические проверки перечислены в [статусе](STATUS.md).

Скачайте архив и его файл `.sha256` из одного доверенного источника. Поместите оба файла в новую пустую папку. Сохраните исходные имена. Контрольные суммы выявляют повреждённые файлы. Подлинность издателя они не подтверждают. При ошибке любой из проверок остановитесь. Не смешивайте файлы разных сборок.

| Система | Окончание имени архива |
| --- | --- |
| Windows | `windows-x86_64.zip` или `windows-arm64.zip` |
| Linux | `linux-x86_64.tar.gz` или `linux-arm64.tar.gz` |
| macOS | `macos-arm64.app.zip` или `macos-x86_64.app.zip` |

В примере подставьте архитектуру скачанного архива. Команды проверяют архив, распаковывают его, сверяют файлы с `SHA256SUMS` и открывают демо без подключения к USB. Сохраните папку целиком, в том числе каталог `audio` рядом с программой. Устанавливать Python и CAVA для запуска не требуется.

## Windows

Откройте PowerShell в папке с архивом. Используйте отдельную папку, даже если на компьютере уже есть установленная версия. Если Windows блокирует неподписанное приложение, соблюдайте правила установки программ на этом компьютере.

```powershell
$ErrorActionPreference = 'Stop'
$name = 'ak-configurator-0.1.0-alpha.2-dev-windows-x86_64'
$archive = "$name.zip"
$expected = ((Get-Content -LiteralPath "$archive.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expected) { throw 'Archive mismatch' }
if (Test-Path -LiteralPath $name) { throw 'Choose an empty directory' }
Expand-Archive -LiteralPath $archive -DestinationPath .
Set-Location -LiteralPath $name
Get-Content -LiteralPath SHA256SUMS | ForEach-Object {
    $expectedHash, $file = $_ -split '  ', 2
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expectedHash) { throw "Mismatch $file" }
}
Start-Process -FilePath .\ak-configurator.exe -ArgumentList '--demo-ak820'
```

Для обычного запуска закройте демо и откройте `ak-configurator.exe`. Для переносной копии не нужны права администратора.

## Linux

Нужны графический рабочий стол и системные библиотеки. Светомузыка использует выход PulseAudio по умолчанию или службу совместимости PipeWire с PulseAudio. Для определения раскладки нужен поддерживаемый сеанс. Подробнее в [инструкции](DESKTOP.md).

```sh
name=ak-configurator-0.1.0-alpha.2-dev-linux-x86_64
sha256sum -c "$name.tar.gz.sha256" &&
test ! -e "$name" &&
tar -xzf "$name.tar.gz" &&
cd "$name" &&
sha256sum -c SHA256SUMS &&
./ak-configurator --demo-ak820
```

Для обычного запуска выполните `./ak-configurator` в распакованной папке.

## macOS

Используйте эти команды при наличии пакета для вашей архитектуры. Нотаризация пробной версии не подтверждена. Учитывайте предупреждения macOS. Светомузыке нужны macOS 14.2 или новее и разрешение на запись системного звука.

```sh
name=ak-configurator-0.1.0-alpha.2-dev-macos-arm64
shasum -a 256 -c "$name.app.zip.sha256" &&
test ! -e "$name" &&
ditto -x -k "$name.app.zip" . &&
cd "$name" &&
shasum -a 256 -c SHA256SUMS &&
open -n AK-Configurator.app --args --demo-ak820
```

Для обычного запуска откройте `AK-Configurator.app`.

## Первый запуск

Попробуйте основной слой, Fn и [подсветку](RGB-PLAN.md). По **F1** откроется справка. [Сервер MCP](MCP.md) запускается только с явными аргументами. Приложение рассчитано на одну конкретную beta.6. Образа для установки в клавиатуру в архиве нет. Прежние проекты и копии не открываются. Для установки приложения не требуется разблокировать клавиатуру, сбрасывать её или записывать в неё данные.

Команда **Выйти** завершает приложение, даже если закрытие окна обычно оставляет его в трее. Чтобы удалить переносную копию, завершите программу и удалите распакованную папку. Сохраните личные проекты и настройки. Для самостоятельной сборки есть [инструкция](BUILD.md).
