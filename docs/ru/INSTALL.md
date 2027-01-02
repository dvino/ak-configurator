[English](../INSTALL.md)

# Как скачать и запустить AK Configurator

Установка приложения не меняет клавиатуру. **Обновление прошивки до 0.7.0-beta.1 сбрасывает настройки клавиатуры.** Сначала запишите нужные назначения. Для знакомства откройте демо без клавиатуры.

## Стабильная версия 0.1.0

Откройте [страницу версии 0.1.0](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0). Выберите систему и процессор. Для большинства компьютеров с Intel или AMD подойдёт `x86_64`. Для Mac с процессором Apple и компьютеров с Windows или Linux на ARM64 выберите `arm64`.

Если на клавиатуре уже стоит beta.7, сначала обновите AK Configurator. Версия прошивки 0.6.0 содержит тот же образ Main; перепрошивка и сброс настроек не нужны. Совместимый формат проектов и резервных копий beta.7 сохранён.

| Система | Intel / AMD · x86_64 | ARM64 |
| --- | --- | --- |
| Windows · установщик | [EXE](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64-setup.exe) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64-setup.exe.sha256) | [EXE](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64-setup.exe) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64-setup.exe.sha256) |
| Windows · переносная | [ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64.zip.sha256) | [ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64.zip.sha256) |
| Linux | [TAR.GZ](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-x86_64.tar.gz) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-x86_64.tar.gz.sha256) | [TAR.GZ](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-arm64.tar.gz) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-arm64.tar.gz.sha256) |
| macOS | [APP.ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-x86_64.app.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-x86_64.app.zip.sha256) | [APP.ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-arm64.app.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-arm64.app.zip.sha256) |

Имена начинаются с `ak-configurator-0.1.0-`. Скачайте **один пакет и его файл `.sha256`** в новую пустую папку. Сохраните исходные имена. Выполняйте команды из этой папки. При необходимости подставьте в пример свою архитектуру. При любой ошибке остановитесь. Контрольная сумма позволяет обнаружить повреждение файла. Подлинность издателя она не подтверждает.

Перед заменой установленной версии завершите приложение и фоновый помощник. Для этого нажмите **Ctrl+Q** в редакторе (**⌘Q** в macOS) или выберите **Выйти из AK Configurator** в трее. Храните проекты отдельно от программы.

После установки справка на русском и английском доступна без сети. Откройте `DESKTOP.ru.md` для редактора или `MCP.ru.md` для MCP. В Windows они лежат рядом с `ak-configurator.exe`, в Linux по умолчанию в `~/.local/share/ak-configurator/current/`. В macOS выберите **Показать содержимое пакета** для `AK-Configurator.app` и откройте `Contents/Resources/`. Ссылки на GitHub требуют подключения к сети.


## Пакеты 0.2.0-beta.1

Когда 0.2.0-beta.1 появится в [списке выпусков](https://github.com/dvino/ak-configurator/releases), откройте эту версию и выберите пакет для своей системы и архитектуры и соответствующий файл `.sha256`. Примеры ниже относятся к опубликованной версии 0.1.0; для бета-версии подставьте точное имя её пакета и проверьте его контрольную сумму. Не смешивайте файлы разных версий.

| Система | x86_64 | arm64 |
| --- | --- | --- |
| Windows · установщик | `ak-configurator-0.2.0-beta.1-windows-x86_64-setup.exe` | `ak-configurator-0.2.0-beta.1-windows-arm64-setup.exe` |
| Windows · переносная | `ak-configurator-0.2.0-beta.1-windows-x86_64.zip` | `ak-configurator-0.2.0-beta.1-windows-arm64.zip` |
| Linux | `ak-configurator-0.2.0-beta.1-linux-x86_64.tar.gz` | `ak-configurator-0.2.0-beta.1-linux-arm64.tar.gz` |
| macOS | `ak-configurator-0.2.0-beta.1-macos-x86_64.app.zip` | `ak-configurator-0.2.0-beta.1-macos-arm64.app.zip` |

Редактор 0.2.0-beta.1 поддерживает только точный образ Main 0.7.0-beta.1. Десять образов beta.5, beta.6 Main и 0.6.0 (совпадает с beta.7 Main) служат только источниками обновления. При переходе с любого из них настройки клавиатуры сбрасываются; импорт и перенос старых проектов и копий недоступны. Сохраните описание раскладки. Образ проверен автономно. Работа на физической клавиатуре не проверена.

В Windows версия 0.1.0 скачивает переносной ZIP. Если вы ставили программу через мастер, скачайте новый `-setup.exe` и его `.sha256` со страницы выпуска. Проверьте сумму установщика перед запуском. Начиная с 0.2.0-beta.1 приложение само скачивает и проверяет установщик. MCP сохраняет его для ручного запуска.

Дождитесь окончания записи на клавиатуру и закройте приложение через **Ctrl+Q**. В мастере выберите **Переносная версия** для обновления распакованного ZIP на месте или **Установить для текущего пользователя** для зарегистрированной установки. Оба режима используют настройки одного пользователя.

## Windows

### Установщик

Для выпуска с установщиком скачайте со страницы этого выпуска файл `-setup.exe` для своей архитектуры и одноимённый файл с окончанием `.sha256`. Проверка переносного архива не распространяется на установщик. В примере для ARM64 замените `x86_64` на `arm64`.

Установщик добавит ярлык в меню «Пуск». Программа устанавливается для текущего пользователя. На ARM64 нужна Windows 11. Установщик и приложение подписаны локальным сертификатом разработчика. Windows может предупредить о недоверенном издателе. Соблюдайте правила установки программ на компьютере. Сохраняйте системные настройки доверия.

Откройте PowerShell в папке с загрузками и выполните команды.

```powershell
$ErrorActionPreference = 'Stop'
$file = 'ak-configurator-0.1.0-windows-x86_64-setup.exe'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'Installer mismatch' }
Start-Process -FilePath ".\$file" -Wait
```

По умолчанию программа находится в `%LOCALAPPDATA%\Programs\AK Configurator`. Копию, установленную этим способом, можно обновить в той же папке. Если установщик сообщает о конфликте, выберите пустую папку. Запустите **AK Configurator** из меню «Пуск». Для знакомства нажмите **Открыть демо AK820**. Удалить программу можно в разделе «Установленные приложения» Windows.

**Мастер установки Windows в версии 0.2.0-beta.1.** Дождитесь окончания записи на клавиатуру, закройте приложение через **Ctrl+Q** и завершите отдельный сервер MCP. Запустите новый `-setup.exe` вручную или из приложения. Перед выбором папки укажите способ установки.

- **Установить для текущего пользователя** обновляет зарегистрированную копию в прежней папке. Если выбрать папку распакованной ZIP-версии, программа появится в меню «Пуск» и в списке установленных приложений Windows.
- **Переносная версия** обновляет распакованную ZIP-копию на месте или создаёт новую копию без ярлыка и программы удаления. Если есть обычная установка, для переносной версии выберите другую папку. В обоих режимах настройки остаются в профиле пользователя.

Для обновления ZIP-копии выберите папку с файлами `ak-configurator.exe`, `manifest.json` и `SHA256SUMS`. Мастер распознаёт опубликованные ZIP той же архитектуры для версий 0.1.0-alpha.1, 0.1.0-beta.1–3 и 0.1.0, а также ZIP, из которого собран сам мастер. В версии 0.2.0-beta.2 мастер также распознаёт ZIP 0.2.0-beta.1. Если проверка не прошла, сохраните старую копию и выберите новую пустую папку.

### Переносной архив ZIP

```powershell
$ErrorActionPreference = 'Stop'
$name = 'ak-configurator-0.1.0-windows-x86_64'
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

Для обычного запуска откройте `ak-configurator.exe` без аргументов. Сохраните папку целиком, включая каталог `audio`. Если раньше для установки использовался скрипт `install-user.ps1`, закройте демо и выполните `.\install-user.ps1` из проверенного распакованного архива. Скрипт обновляет только установленные им копии. Для их удаления предусмотрен `.\uninstall-user.ps1`. Если программа устанавливалась графическим установщиком, обновляйте её тем же способом.

## Linux

Нужно графическое окружение с GTK 3, OpenGL, D-Bus и udev. Светомузыка использует выход по умолчанию в PulseAudio или службу PulseAudio в PipeWire. Команды проверят архив и его содержимое, затем запустят демо без доступа к USB.

```sh
name=ak-configurator-0.1.0-linux-x86_64
sha256sum -c "$name.tar.gz.sha256" &&
test ! -e "$name" &&
tar -xzf "$name.tar.gz" &&
cd "$name" &&
sha256sum -c SHA256SUMS &&
./ak-configurator --demo-ak820
```

После выхода запустите `./ak-configurator` без аргументов или выполните `sh ./install-user.sh` для установки в домашний каталог с ярлыком. Для удаления установленной таким способом копии выполните `sh ./uninstall-user.sh`. Для светомузыки нужен каталог `audio` рядом с программой.

Если при подключении проводной AK820 появится кнопка **Настроить доступ**, нажмите её. Для установки правила udev потребуется подтверждение администратора. Само приложение запускайте от обычного пользователя. Подробнее о доступе и языке ввода в [руководстве](DESKTOP.md).

## macOS

Откройте Терминал в папке с загрузками. Приложение не проходило нотариальную проверку Apple. Учитывайте предупреждения системы. Для светомузыки нужны macOS 14.2 или новее и разрешение на захват системного звука.

```sh
name=ak-configurator-0.1.0-macos-arm64
shasum -a 256 -c "$name.app.zip.sha256" &&
test ! -e "$name" &&
ditto -x -k "$name.app.zip" . &&
cd "$name" &&
shasum -a 256 -c SHA256SUMS &&
open -n AK-Configurator.app --args --demo-ak820
```

Для обычного запуска откройте `AK-Configurator.app`. Для установки в домашний каталог закройте приложение и выполните `sh ./install-user.sh` из распакованной папки. Скрипт установит программу в `~/Applications/AK-Configurator.app`. Для удаления этой копии выполните `sh ./uninstall-user.sh`.

## Первый запуск и обновления

Чтобы проверить [язык ввода](DESKTOP.md#настроить-индикатор-языка), запустите приложение без параметра `--demo-ak820`. Проверить язык можно уже на экране подключения, даже без клавиатуры.

Попробуйте основную раскладку, слой Fn, [подсветку](RGB-PLAN.md) и справку по **F1**. Устанавливать Python и CAVA отдельно не требуется. [MCP](MCP.md) запускается только по явной команде.

Проверка обновлений приложения выполняется по желанию. В обычном режиме откройте **Настройки → О приложении**, включите **Показывать бета-версии** и нажмите **Проверить обновления**. Программа проверит загруженный архив. Завершите её работу и следуйте инструкции для своего способа установки. Переносную версию распакуйте в новую папку. Избегайте смешивания файлов разных версий. Для удаления переносной копии закройте приложение и удалите только распакованную папку.

Редактор 0.1.0 поддерживает единственную [сборку Main 0.6.0 (beta.7)](https://github.com/dvino/ak820/releases/tag/v0.6.0) для проводной AK820. Проекты и резервные копии несовместимых прошивок открыть нельзя. См. [совместимость](STATUS.md) и [сборку из исходников](BUILD.md).
