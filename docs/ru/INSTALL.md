[English](../INSTALL.md)

# Как скачать и запустить AK Configurator

Пробная версия **0.1.0-alpha.2-dev** пока не опубликована. Локальные переносные сборки не подписаны. В GitHub Actions также готовятся установщики для Windows. На странице [Windows alpha.1](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-alpha.1) находится предыдущее приложение. Доступные сборки и фактические проверки перечислены в [статусе](STATUS.md).

Скачайте архив и его файл `.sha256` из одного доверенного источника. Поместите оба файла в новую пустую папку. Сохраните исходные имена. Контрольные суммы выявляют повреждённые файлы. Подлинность издателя они не подтверждают. При ошибке любой из проверок остановитесь. Не смешивайте файлы разных сборок.

| Система | Окончание имени архива |
| --- | --- |
| Windows | `windows-x86_64.zip` или `windows-arm64.zip` |
| Linux | `linux-x86_64.tar.gz` или `linux-arm64.tar.gz` |
| macOS | `macos-arm64.app.zip` или `macos-x86_64.app.zip` |

В примере подставьте архитектуру скачанного архива. Команды проверяют архив, распаковывают его, сверяют файлы с `SHA256SUMS` и открывают демо без подключения к USB. Сохраните папку целиком, в том числе каталог `audio` рядом с программой. Устанавливать Python и CAVA для запуска не требуется.

Перед заменой установленной версии завершите приложение и фоновый помощник. Для этого нажмите **Ctrl+Q** в редакторе (**⌘Q** в macOS) или выберите **Выйти из AK Configurator** в трее. Храните проекты отдельно от программы.

## Windows

### Установщик

Порядок обновления относится к выпускам с установщиком. Имена в примере соответствуют версии исходников. Для другого выпуска укажите номер и архитектуру скачанного файла.

Для выпуска с установщиком скачайте со страницы этого выпуска файл `-setup.exe` для своей архитектуры и одноимённый файл с окончанием `.sha256`. Проверка переносного архива не распространяется на установщик. В примере для ARM64 замените `x86_64` на `arm64`.

Установщик добавит ярлык в меню «Пуск». Программа устанавливается для текущего пользователя. На ARM64 нужна Windows 11. Установщик и приложение подписаны локальным сертификатом разработчика. Windows может предупредить о недоверенном издателе. Соблюдайте правила установки программ на компьютере. Сохраняйте системные настройки доверия.

Откройте PowerShell в папке с загрузками и выполните команды.

```powershell
$ErrorActionPreference = 'Stop'
$file = 'ak-configurator-0.1.0-alpha.2-dev-windows-x86_64-setup.exe'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'Installer mismatch' }
Start-Process -FilePath ".\$file" -Wait
```

По умолчанию программа находится в `%LOCALAPPDATA%\Programs\AK Configurator`. Копию, установленную этим способом, можно обновить в той же папке. Если установщик сообщает о конфликте, выберите пустую папку. Запустите **AK Configurator** из меню «Пуск». Для знакомства нажмите **Открыть демо AK820**. Удалить программу можно в разделе «Установленные приложения» Windows.

### Переносной архив ZIP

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
