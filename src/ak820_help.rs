use crate::i18n::Language;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub(crate) struct Topic {
    pub id: String,
    pub title: String,
    pub body: String,
}

static EN_TOPICS: OnceLock<Vec<Topic>> = OnceLock::new();
static RU_TOPICS: OnceLock<Vec<Topic>> = OnceLock::new();

pub(crate) fn topics(language: Language) -> &'static [Topic] {
    match language {
        Language::English => EN_TOPICS.get_or_init(|| build_topics(false)),
        Language::Russian => RU_TOPICS.get_or_init(|| build_topics(true)),
    }
}

pub(crate) fn matching_topics(content: &[Topic], query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    content
        .iter()
        .enumerate()
        .filter_map(|(index, topic)| {
            let text = format!("{}\n{}", topic.title, topic.body).to_lowercase();
            words
                .iter()
                .all(|word| text.contains(word))
                .then_some(index)
        })
        .collect()
}

// Keep the IDs stable: contextual help links and saved window state use them.
fn build_topics(ru: bool) -> Vec<Topic> {
    CONTENT
        .iter()
        .map(|(id, en_title, ru_title, en, russian)| Topic {
            id: (*id).into(),
            title: if ru { *ru_title } else { *en_title }.into(),
            body: if ru { *russian } else { *en }.into(),
        })
        .collect()
}

// Each feature is described independently so that both the table of contents
// and full-text search lead to the relevant instructions.
const CONTENT: &[(&str, &str, &str, &str, &str)] = &[
    ("supported-firmware", "Getting started", "С чего начать",
     "For a first look, choose Open AK820 demo on the connection screen. A separate window opens with the standard layout. Click a key to change it or select layer 1 to see what Fn does. The demo never contacts a keyboard.\n\nFor the wired AK820, connect by USB. About the keyboard shows the detected version. With beta.5 the update page opens automatically. With beta.6 you can edit the keyboard. Before changing it, open Layout → Backups and reset and save a backup.",
     "Нажмите «Открыть демо AK820» на экране подключения. В отдельном окне откроется стандартная раскладка. Щёлкните по клавише, чтобы изменить её действие. Перейдите на слой 1, чтобы увидеть назначения с Fn. Демо работает без доступа к клавиатуре.\n\nПодключите проводную AK820 по USB. В разделе «О клавиатуре» появится версия. Для beta.5 сразу откроется обновление. В beta.6 можно менять настройки клавиатуры. Перед первой правкой откройте «Раскладка → Копии и сброс» и сохраните копию."),
    ("read-write", "Reading and editing", "Чтение и редактирование",
     "On a verified beta.6 keyboard, select a key or an encoder direction and choose its new action. Use Advanced for macros, combos and key behavior. The app checks saved changes by reading them back. If a lock appears, follow the prompt on screen.\n\nTo experiment without changing the keyboard, open the demo and use Layout → Offline project. Input language settings and scene assignments stay on the computer.",
     "На подключённой AK820 с beta.6 выберите клавишу или направление вращения ручки и назначьте действие. Макросы, комбо и поведение клавиш находятся в меню «Дополнительно». Приложение повторно читает настройки и проверяет запись. Если появится запрос на разблокировку, следуйте подсказке.\n\nЧтобы попробовать изменения без записи в клавиатуру, откройте демо и выберите «Раскладка → Офлайн-проект». Настройки языка ввода и привязка сцен к программам хранятся на компьютере."),
    ("layers-modules", "Keys, layers and encoder", "Клавиши, слои и энкодер",
     "Select one of the six layers above the keyboard. Layer 0 is the base. In the standard layout Fn activates layer 1 while held. A transparent key uses the action from the next active layer below it. An empty key sends nothing. Layers 1 and 2 together activate layer 3.\n\nClick the knob to assign its press. Select either direction to change the turn action. Turning adjusts the volume by default. Hold Fn to rewind or fast-forward. The left and right arrow keys switch the displayed layer outside text fields and dialogs.",
     "Выберите один из шести слоёв над клавиатурой. Слой 0 основной. В стандартной раскладке при удержании Fn включается слой 1. Прозрачная клавиша берёт действие с нижнего активного слоя, пустая ничего не отправляет. Слои 1 и 2 вместе включают слой 3.\n\nНажатие на ручку и повороты в обе стороны настраиваются отдельно. По умолчанию ручка меняет громкость, с Fn перематывает запись. Стрелками влево и вправо можно листать слои, когда курсор вне поля ввода и нет открытых диалогов."),
    ("typing-actions", "Typing shortcuts", "Возможности набора",
     "A tap/hold key sends its tap action on a quick press and a modifier or layer while held. Caps Word types a word in capitals: hold both Shift keys or quickly press left Shift twice. Repeat sends the last eligible key; Alternate Repeat sends its opposite for supported pairs.",
     "Клавиша с двойным действием отправляет одно действие при коротком нажатии и включает модификатор или слой при удержании. Caps Word помогает набрать слово заглавными: удерживайте оба Shift или дважды быстро нажмите левый Shift. Repeat повторяет последнее подходящее нажатие, а Alternate Repeat отправляет обратное для известных пар."),
    ("macros-combo", "Macros and Combo", "Макросы и комбо",
     "Open Advanced → Macros. Choose a slot, add actions and assign the macro to a key. The 16 slots share 8192 bytes. Use ASCII for text. A physical key can run a macro on tap and activate a layer on hold.\n\nIn Advanced → Combo, choose two distinct basic keys and a result. There are eight slots. Results include media keys and Caps Word. Change the shared 40 ms interval in Key behavior.",
     "В разделе «Дополнительно → Макросы» выберите ячейку, добавьте действия и назначьте макрос клавише. На 16 ячеек отведено 8192 байта. Для текста используйте ASCII. Одна клавиша может запускать макрос по нажатию и включать слой при удержании.\n\nВ разделе «Дополнительно → Комбо» выберите две разные обычные клавиши и результат. Доступно восемь комбо. Среди результатов есть мультимедийные клавиши и Caps Word. Общий интервал в 40 мс можно изменить в разделе «Поведение клавиш»."),
    ("lighting-palettes", "Lighting and scenes", "Подсветка и сцены",
     "Open Config → RGB. Built-in shows the keyboard effects. On a connected keyboard, changes are temporary until you click Save to keyboard. Try a reactive effect and click a key in the preview. In Scenes, pick a preset, select keys and click a color. Ctrl or Cmd adds or removes individual keys. Shift selects a range. The knob has no LED.\n\nLayers adds moving effects to a group of keys. Quiet hours limits brightness at night. Use Files to exchange scenes. The demo shows the result on screen. On a verified keyboard, Start plays your scene from the computer. Stop ends the stream. Stop and restore effect also returns to the previous built-in lighting when available.",
     "Откройте «Настройки → RGB». На вкладке «Эффекты» изменения действуют временно. Чтобы оставить их, нажмите «Сохранить в клавиатуре». Для пробы выберите эффект с реакцией на нажатие и щёлкните по клавише на экране. На вкладке «Сцены» выберите заготовку, выделите клавиши и нажмите на цвет. Ctrl или Cmd меняет выделение одной клавиши, Shift выделяет диапазон. У ручки нет светодиода.\n\nВ «Слоях» можно добавить движение на части клавиатуры. «Ночной режим» ограничивает яркость по времени, «Файлы» позволяют обмениваться сценами. В демо виден результат на экране. С проверенной клавиатурой нажмите «Включить». Кнопка «Остановить» завершает передачу цветов. Чтобы сразу вернуть прежнюю подсветку, воспользуйтесь кнопкой «Остановить и вернуть эффект», когда она доступна."),
    ("lighting-apps", "Lighting for apps and games", "Подсветка для программ и игр",
     "In Config → RGB → Apps, choose a running application or enter its process name. Pick Game · WASD and click Assign. To use your own colors, choose From editor. Reassign the scene to update its saved copy after editing.\n\nUse In the app and Desktop to compare the two looks in the demo. On a verified keyboard, click Start and bring the game to the foreground. Switching away or closing it brings back the desktop scene. If the active app cannot be identified, the desktop scene stays on. Up to 16 apps can have assignments.",
     "Откройте «Настройки → RGB → Программы». Выберите запущенную программу или введите имя процесса. Выберите «Игра · WASD» и нажмите «Назначить». Для своих цветов выберите «Из редактора». Если потом измените сцену в редакторе, заново сохраните её для программы.\n\nВ демо сравните варианты «В программе» и «Рабочий стол». На проверенной клавиатуре нажмите «Включить» и перейдите в игру. Если свернуть игру, закрыть её или перейти в другое окно, вернётся обычная сцена. Она же останется, если система не сообщит активное окно. Можно настроить до 16 программ."),
    ("lighting-music", "Music and system audio", "Музыка и светомузыка",
     "Open Config → RGB → Music. Choose a pattern and colors. Use the test signal to adjust the preview. For sharper beats, reduce smoothing. If the bars barely move, turn on auto gain or increase sensitivity.\n\nStart uses the computer’s audio output through CAVA on supported systems. Stop ends capture. Audio stays on the computer and is never recorded. The demo always uses a test signal.",
     "Откройте «Настройки → RGB → Музыка». Выберите рисунок и цвета. Посмотрите результат на тестовом сигнале. Чтобы подсветка чётче реагировала на удары, уменьшите сглаживание. Если полосы почти не двигаются, включите автоусиление или увеличьте чувствительность.\n\nКнопка «Включить» подключает системный звук через CAVA на поддерживаемых системах. «Остановить» завершает захват. Звук остаётся на компьютере и не записывается. В демо всегда используется тестовый сигнал."),
    ("lighting-openrgb", "Receive colors from OpenRGB clients", "Цвета из других программ через OpenRGB",
     "In Config → RGB → OpenRGB, select the port and click Receive colors. In the OpenRGB SDK client on this computer, enter the address and port shown. One client at a time can set the whole keyboard or individual LEDs. Stop closes the connection and the port.\n\nIn the demo, choose Whole keyboard or Single key to try a color. The demo does not open a port.",
     "Откройте «Настройки → RGB → OpenRGB», выберите порт и нажмите «Принимать цвета». Укажите показанные адрес и порт в программе с поддержкой OpenRGB SDK на этом компьютере. Одновременно подключается одна программа. Она может задать цвета всей клавиатуры или отдельных клавиш. Кнопка «Остановить» закрывает соединение и порт.\n\nВ демо можно выбрать «Вся клавиатура» или «Одна клавиша» и попробовать передачу цвета без открытия порта."),
    ("offline-projects", "Local projects", "Локальные проекты",
     "Open Layout → Offline project in the demo. Use Save to create a new .ak820project.json file. Choose a fresh name each time. Use Open to return to the saved layout. Undo is available after loading a project.\n\nA local project holds the keymap, encoder directions, macros, advanced actions and key behavior. The editor accepts only matching version 3 projects. Keep the file private if it contains personal macros. RGB scenes use separate files.",
     "В демо откройте «Раскладка → Офлайн-проект». Нажмите «Сохранить» и укажите новое имя файла .ak820project.json. Чтобы вернуться к работе, нажмите «Открыть». Загрузку проекта можно отменить.\n\nПроект содержит раскладку, действия ручки, макросы, дополнительные действия и настройки поведения клавиш. Редактор открывает только подходящие проекты версии 3. Если в файле есть личные макросы, храните его в надёжном месте. Для сцен RGB используются отдельные файлы."),
    ("firmware-files", "Firmware files", "Файлы прошивки",
     "About the keyboard checks which firmware matches the device. Renaming a file or choosing a similar image cannot enable installation. The app does not offer a file picker for firmware.",
     "Приложение проверяет, какое обновление подходит именно этой клавиатуре. Результат виден в разделе «О клавиатуре». Переименование файла не изменит результат проверки. Выбирать файл прошивки вручную не требуется."),
    ("backups-restore", "Backup and restore", "Резервная копия и восстановление",
     "Open Layout → Backups and reset. Save backup reads and checks the keyboard settings. Choose a copy from the list or open its manifest.json, then select Restore backup. Keep the whole folder private. It can contain your macros and keyboard memory.\n\nReset keyboard returns keys, encoder, advanced actions and lighting to factory settings and clears all 16 saved macros. The firmware version stays the same. Before a reset or restore the app saves a copy of the current settings. Wait for the prompt, then hold Esc and left Ctrl together for three seconds. Keep the cable connected until verification finishes. Only matching backups can be restored.\n\nIf a macro upload was interrupted, choose Clear macros. This saves the memory snapshot and clears only the disabled macros after a new hold. To restore them, use an earlier backup.",
     "Откройте «Раскладка → Копии и сброс». Кнопка «Сохранить копию» читает и проверяет настройки клавиатуры. Для восстановления выберите копию из списка или откройте её файл manifest.json и нажмите «Восстановить копию». Храните папку целиком и не отправляйте её другим людям. В ней могут быть личные макросы и данные из памяти клавиатуры.\n\nКнопка «Сбросить настройки» возвращает заводские назначения клавиш и энкодера, дополнительные действия и подсветку, очищает все 16 макросов. Версия прошивки остаётся прежней. Перед сбросом и восстановлением приложение сохраняет текущие настройки. Дождитесь подсказки и удерживайте Esc и левый Ctrl вместе три секунды. Не отключайте кабель до конца проверки. Для восстановления годятся только совместимые копии.\n\nЕсли запись макросов прервалась, нажмите «Очистить макросы». Приложение сохранит снимок памяти и после нового удержания клавиш очистит только отключённые макросы. Чтобы вернуть их, понадобится более ранняя копия."),
    ("firmware-install-recovery", "Updating the keyboard", "Обновление клавиатуры",
     "The app checks for firmware updates when you connect and once a day. Open Layout → About the keyboard to see the current version and what will happen to your settings. With beta.5 you can also install the bundled beta.6 offline. There is no backward compatibility. Keyboard settings will be reset. Projects and the input language indicator settings on this computer stay in place.\n\nClick Update. Wait for the prompt, then hold Esc and left Ctrl together for three seconds. If either key is down already, release both first. Keep the keyboard connected until verification finishes. Cancel is available until the loader takes over. A previous unlock does not confirm the update.",
     "Приложение ищет обновления прошивки при подключении и раз в сутки. В разделе «Раскладка → О клавиатуре» видно, какая версия установлена и что будет с настройками. С beta.5 можно перейти на встроенную beta.6 даже без сети. Нет обратной совместимости. Настройки клавиатуры будут сброшены. Проекты и настройки индикатора языка на компьютере сохранятся.\n\nНажмите «Обновить». Дождитесь подсказки и удерживайте Esc и левый Ctrl вместе три секунды. Если клавиши уже нажаты, сначала отпустите их. Не отключайте клавиатуру до конца проверки. Отменить обновление можно до передачи управления загрузчику. Предыдущая разблокировка не засчитывается."),
    ("os-layout-helper", "Input language indicator", "Индикатор языка ввода",
     "Open Config → Input language. Switch between English and Russian and watch the first row. If it changes, enable the OS light. Try off for English and breathing for Russian. The app follows the system input language while running. The C and W lights work independently.\n\nIf the first row says Unavailable, check which language is active. The app needs a supported system source. Linux uses X11, KDE or GNOME with IBus. On Wayland a supported desktop service is required. Other languages leave the keyboard in control. Without updates, the keyboard resumes control within three seconds.",
     "Откройте «Настройки → Язык ввода». Переключитесь между английским и русским и проверьте первую строку. Если язык меняется, включите индикатор OS. Например, для английского оставьте его погашенным, для русского выберите пульсацию. Помощник отслеживает язык, пока приложение работает. Индикаторы C и W работают независимо.\n\nЕсли в первой строке «Недоступен», проверьте текущий язык и сеанс системы. В Linux доступны X11, KDE и GNOME с IBus. Для Wayland нужна поддерживаемая служба рабочего стола. При выборе другого языка индикатором управляет клавиатура. Когда приложение перестаёт передавать язык, клавиатура снова управляет индикатором через три секунды."),
    ("application-settings-updates", "Application settings", "Настройки приложения",
     "Open Config → App settings to change the interface language, theme or scale. Config → Input language controls the OS light independently of the interface language. F1 opens this help. Use the search field to find a function in the current language.",
     "Откройте «Настройки → Настройки приложения», чтобы выбрать язык интерфейса, тему и масштаб. В разделе «Настройки → Язык ввода» отдельно настраивается индикатор OS. Клавиша F1 открывает эту справку. Введите название функции в строке поиска."),
    ("connection-read-errors", "Connection and read errors", "Подключение и ошибки чтения",
     "Check the USB cable and select the keyboard again. If a read fails or times out, stop the operation and inspect the message. An unknown identity cannot be treated as a supported device.",
     "Проверьте USB-кабель и снова выберите клавиатуру. При ошибке или тайм-ауте чтения остановите операцию и изучите сообщение. Неизвестное устройство нельзя считать поддерживаемым."),
    ("troubleshooting-recovery", "Troubleshooting", "Решение проблем",
     "If an operation reports a storage fault or mismatched readback, stop. Do not blindly retry, reset or restore. Offline results do not prove physical behavior.",
     "При ошибке хранилища или несовпадении проверочного чтения остановитесь. Не повторяйте операцию, не сбрасывайте и не восстанавливайте устройство вслепую. Офлайн-проверки не подтверждают работу на устройстве."),
    ("feature-nkro", "NKRO reports", "Отчёты NKRO",
     "NKRO allows more simultaneous keys when the host supports it. Boot protocol uses 6KRO. See NKRO control for switching during a session.",
     "NKRO позволяет передавать больше одновременных нажатий, если компьютер поддерживает этот режим. Boot-протокол использует 6KRO. Переключение описано в теме «Управление NKRO»."),
    ("feature-grave-escape", "Grave Escape", "Grave Escape",
     "Assign Grave Escape to a physical key. It sends Esc normally and Grave with Shift or GUI by default. To change the modifier rules, open Advanced → Key behavior → Esc and Caps Word. The input language determines the printed character.",
     "Назначьте Grave Escape обычной клавише. По умолчанию она отправляет Esc, а с Shift или GUI — обратную кавычку. Правила для модификаторов меняются в разделе «Дополнительно → Поведение клавиш → Esc и Caps Word». Итоговый символ зависит от языка ввода."),
    ("feature-vialrgb-direct", "Direct colors", "Цвета Direct",
     "Direct carries a complete frame of 82 HSV colors in temporary memory. Brightness is capped at 160. Reading the palette leaves the current effect as it is. Save a palette to keep the colors on your computer. A palette captures one frame. A scene also includes the layers and animation.",
     "В режиме Direct компьютер передаёт сразу 82 цвета HSV. Верхняя граница яркости — 160. Кадр хранится во временной памяти. При чтении палитры текущий эффект продолжает работать. Чтобы оставить цвета на компьютере, сохраните палитру. В ней будет один кадр. Сцена сохраняет также слои и анимацию."),
    ("feature-tap-dance", "Tap Dance", "Tap Dance",
     "In Advanced → Tap Dance, choose one of eight entries and assign supported actions for taps, holds or repeated taps. Assign that entry to a physical key. Changes can be explored in a local project.",
     "В разделе «Дополнительно → Tap Dance» выберите одну из восьми записей и задайте доступные действия для нажатия, удержания и повторных нажатий. Назначьте запись физической клавише. Изменения можно изучать в локальном проекте."),
    ("feature-key-overrides", "Key Overrides", "Переопределения клавиш",
     "In Advanced → Key Overrides, choose one of eight rows, a trigger, modifiers, layers and a replacement. The replacement applies only when its conditions match. Available keys are limited; edit locally while device writes are unavailable.",
     "В разделе «Дополнительно → Key Overrides» выберите одну из восьми строк, исходную клавишу, модификаторы, слои и замену. Замена действует только при совпадении условий. Набор клавиш ограничен; пока запись недоступна, редактируйте локально."),
    ("feature-qmk-settings", "Key behavior and timing", "Поведение клавиш и интервалы",
     "Open Advanced → Key behavior. The default intervals are 40 ms for Combo, 200 ms for tap or hold, 175 ms for Auto Shift and 300 ms for Leader. Both Combo pages use the same interval, from 0 to 10,000 ms. Zero leaves no time for the second key. Set the One Shot timeout to 0 to wait indefinitely.\n\nUse Esc and Caps Word to choose English or Russian word rules. This does not switch the computer’s input language. AK Configurator reads the Caps Word language and Leader timeout separately from the eight settings shown in Vial.",
     "Откройте «Дополнительно → Поведение клавиш». Стандартные интервалы для комбо — 40 мс, для нажатия и удержания — 200 мс, для Auto Shift — 175 мс, для Leader — 300 мс. В обоих разделах интервал комбо общий, от 0 до 10 000 мс. При нуле для второго нажатия времени нет. У One Shot ноль снимает ограничение по времени.\n\nВ разделе «Esc и Caps Word» выберите русские или английские правила для слов. Язык ввода на компьютере останется прежним. В Vial видны восемь общих настроек. Правила Caps Word и время ожидания Leader конфигуратор читает отдельно."),
    ("feature-mac-pc", "Mac/PC mode", "Режим Mac/PC",
     "Assign the Mac/PC action to a key to swap left and right Alt/GUI mappings for the session. It does not detect the computer, change the function row or reproduce a complete Mac layout.",
     "Назначьте клавише действие Mac/PC для обмена левых и правых Alt/GUI в текущем сеансе. Режим не определяет компьютер, не меняет ряд функциональных клавиш и не воспроизводит полную раскладку Mac."),
    ("feature-os-indicators", "OS indicator", "Индикатор OS",
     "Open Config → Input language and enable the indicator. Choose its behavior for English and Russian. The application supplies the language; the keyboard does not detect it. Without updates the temporary override expires after three seconds.",
     "Откройте «Настройки → Язык ввода» и включите индикатор. Выберите его поведение для английского и русского языка. Язык сообщает приложение; клавиатура сама его не определяет. Без обновлений временное управление истекает через три секунды."),
    ("feature-leader", "Leader", "Leader",
     "Assign Leader to a physical key. Press it, then one basic selector within 300 ms by default to run a saved Vial macro. For example, Leader then 1 runs macro 0; 1–9 select macros 0–8, 0 selects 9, and A–F select 10–15. It uses one prefix and one selector; an encoder or virtual action cannot be the prefix.",
     "Назначьте Leader физической клавише. Нажмите её, затем одну обычную клавишу выбора в течение 300 мс по умолчанию, чтобы запустить сохранённый макрос Vial. Например, Leader затем 1 запускает макрос 0; 1–9 выбирают макросы 0–8, 0 выбирает 9, A–F — 10–15. Используются один префикс и одна клавиша выбора; энкодер и виртуальное действие не могут быть префиксом."),
    ("feature-nkro-control", "NKRO control", "Управление NKRO",
     "Assign an NKRO control action to switch between NKRO and 6KRO. The change lasts for the session and clears held keys and pending actions when switching.",
     "Назначьте действие управления NKRO для переключения между NKRO и 6KRO. Режим действует в текущем сеансе; переключение сбрасывает удерживаемые клавиши и ожидающие действия."),
    ("feature-one-shot", "One Shot modifiers", "Одноразовые модификаторы One Shot",
     "Assign a One Shot modifier, tap it, then press the key that needs the modifier. You need not hold both together. Only modifiers are supported: no One Shot layers, locking or tap-toggle. The default timeout is unlimited.",
     "Назначьте одноразовый модификатор One Shot, нажмите его, затем нужную клавишу. Удерживать их вместе не требуется. Поддерживаются только модификаторы: одноразовых слоёв, блокировки и tap-toggle нет. По умолчанию время ожидания не ограничено."),
    ("feature-space-cadet", "Space Cadet", "Space Cadet",
     "Assign a Space Cadet action to a physical key. Tap sends a parenthesis or Enter; hold acts as Shift. These actions use tap/hold timing and cannot be Combo inputs.",
     "Назначьте Space Cadet физической клавише. Короткое нажатие отправляет скобку или Enter, удержание работает как Shift. Действия используют интервал нажатия/удержания и не могут быть входами Combo."),
    ("feature-mouse-keys", "Mouse Keys", "Управление мышью с клавиатуры",
     "Assign mouse movement, wheel or button actions to keys. Hold a movement or button key to use it; release it to stop. Cursor and wheel timing is fixed in this implementation.",
     "Назначьте клавишам движение указателя, прокрутку или кнопки мыши. Удерживайте клавишу движения или кнопки и отпустите её для остановки. Интервалы указателя и прокрутки фиксированы."),
    ("feature-auto-shift", "Auto Shift", "Auto Shift",
     "Auto Shift starts off. To try it, open Advanced → Key behavior → Auto Shift. Enable Shift on hold and select letters, the number row or the Tab and symbols group. By default, holding a selected key for 175 ms types its shifted character. With modifiers extends this behavior to shortcuts.\n\nKey repeat lets you hold a key to repeat it. For one character per hold, also enable Single tap on hold. To repeat that character, quickly press the key again and hold.\n\nAS_ON, AS_OFF and AS_TOGG change Auto Shift for the current keyboard session.",
     "По умолчанию Auto Shift выключен. Откройте «Дополнительно → Поведение клавиш → Auto Shift». Включите «Shift при удержании» и выберите буквы, цифровой ряд или группу «Tab и знаки». Удерживайте клавишу 175 мс, чтобы ввести символ с Shift. Порог можно изменить. Переключатель «С модификаторами» добавит такое же поведение в сочетаниях клавиш.\n\n«Автоповтор» позволяет повторять символ удержанием. Если нужен один символ, дополнительно включите «Один раз при удержании». Для повтора сразу нажмите ту же клавишу ещё раз и удерживайте.\n\nДействия AS_ON, AS_OFF и AS_TOGG позволяют управлять Auto Shift до перезапуска клавиатуры."),
    ("feature-gui-lock", "GUI lock", "Блокировка GUI",
     "Assign GUI lock to a key and use it to suppress or restore GUI modifier output for the session. The W indicator pulses while locked unless a higher layer takes priority. It starts unlocked.",
     "Назначьте клавише блокировку GUI и используйте её для отключения или возврата модификатора GUI на время сеанса. При блокировке индикатор W пульсирует, если его не перекрывает более высокий слой. Изначально блокировка выключена."),
    ("feature-ctrl-gui-swap", "Ctrl/GUI swap", "Обмен Ctrl и GUI",
     "Assign Ctrl/GUI swap to a key to exchange left and right Ctrl and GUI mappings for the session. It does not change the computer's layout or save a permanent Magic setting.",
     "Назначьте клавише обмен Ctrl и GUI, чтобы поменять местами левые и правые Ctrl и GUI на время сеанса. Это не меняет раскладку компьютера и не сохраняет постоянную настройку Magic."),
    ("feature-dynamic-macros", "Dynamic Macros", "Временные макросы",
     "Assign the Dynamic Macro record, stop and play actions to keys. Use DM_REC1 or DM_REC2 to start, DM_RSTP to stop, and DM_PLY1 or DM_PLY2 to play. Starting a recording replaces that slot. Two RAM slots hold up to 16 completed taps each; restarting clears them. These are separate from the 16 saved Vial macros.",
     "Назначьте клавишам запись, остановку и воспроизведение Dynamic Macro. DM_REC1 или DM_REC2 начинает запись, DM_RSTP останавливает её, DM_PLY1 или DM_PLY2 воспроизводит. Новая запись заменяет содержимое выбранной ячейки. Две записи в ОЗУ содержат до 16 завершённых нажатий каждая и очищаются при перезапуске. Они не связаны с 16 сохранёнными макросами Vial."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_modules_have_bilingual_searchable_help() {
        for language in Language::ALL {
            let topics = topics(language);
            for id in crate::ak820_current::MODULES {
                let topic = topics
                    .iter()
                    .find(|topic| topic.id == format!("feature-{id}"))
                    .unwrap();
                assert!(!topic.title.is_empty() && topic.body.len() > 40, "{id}");
            }
            assert_eq!(
                topics
                    .iter()
                    .filter(|topic| topic.id.starts_with("feature-"))
                    .count(),
                17
            );
            let all = topics
                .iter()
                .map(|t| format!("{} {}", t.title, t.body))
                .collect::<String>()
                .to_lowercase();
            assert!(!all.contains("beta.3"));
            assert!(all.contains("beta.5") && all.contains("beta.6"));
            assert!(
                all.contains("no backward compatibility")
                    || all.contains("нет обратной совместимости")
            );
            assert!(!all.contains("profiles") && !all.contains("профил"));
        }
    }

    #[test]
    fn new_paths_and_sources_are_searchable_in_both_languages() {
        for (en, ru, expected) in [
            (
                "Open AK820 demo",
                "Открыть демо AK820",
                "supported-firmware",
            ),
            ("Game WASD", "Игра WASD", "lighting-apps"),
            ("system audio", "светомузыка", "lighting-music"),
            ("OpenRGB port", "OpenRGB порт", "lighting-openrgb"),
            (
                "Auto Shift starts off",
                "Auto Shift выключен",
                "feature-auto-shift",
            ),
            (
                "key behavior 40",
                "Поведение клавиш 40",
                "feature-qmk-settings",
            ),
            (
                "Single tap on hold",
                "Один раз при удержании",
                "feature-auto-shift",
            ),
            (
                "Vial Leader Caps Word",
                "Vial Leader Caps Word",
                "feature-qmk-settings",
            ),
            ("Update Ctrl", "Обновить Ctrl", "firmware-install-recovery"),
            ("Reset Esc Ctrl", "Сброс Esc Ctrl", "backups-restore"),
            (
                "Save to keyboard",
                "Сохранить в клавиатуре",
                "lighting-palettes",
            ),
        ] {
            for (lang, words) in [(Language::English, en), (Language::Russian, ru)] {
                let content = topics(lang);
                assert!(
                    matching_topics(content, words)
                        .iter()
                        .any(|&i| content[i].id == expected),
                    "{expected} in {words}"
                );
            }
        }
    }

    #[test]
    fn candidate_limits_are_visible() {
        for language in Language::ALL {
            let all = topics(language)
                .iter()
                .map(|t| t.body.as_str())
                .collect::<String>();
            for limit in ["8192", "175", "300", "82"] {
                assert!(all.contains(limit));
            }
            assert!(!all.contains("Permissive Hold"));
        }
    }
}
