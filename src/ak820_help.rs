use crate::i18n::Language;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub(crate) struct Topic {
    pub id: String,
    pub title: String,
    pub body: String,
    search_text: OnceLock<String>,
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
    if words.is_empty() {
        return (0..content.len()).collect();
    }
    content
        .iter()
        .enumerate()
        .filter_map(|(index, topic)| {
            let text = topic.search_text.get_or_init(|| {
                format!("{}\n{}", topic.title, topic.body).to_lowercase()
            });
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
            search_text: OnceLock::new(),
        })
        .collect()
}

// Each feature is described independently so that both the table of contents
// and full-text search lead to the relevant instructions.
const CONTENT: &[(&str, &str, &str, &str, &str)] = &[
    ("supported-firmware", "Getting started", "С чего начать",
     "For a first look, choose Open AK820 demo on the connection screen. A separate window opens with the standard layout. Click a key to change it or select layer 1 to see what Fn does. The demo never contacts a keyboard.\n\nFor the wired AK820, connect by USB. About the keyboard shows the detected version. The update page opens automatically for the ten supported beta.5 builds, beta.6 Main and 0.6.0 (beta.7 Main). Only the verified 0.7.0-beta.1 Main build opens in the editor. Before changing it, open Layout → Backups and reset and save a backup.",
     "Нажмите «Открыть демо AK820» на экране подключения. В отдельном окне откроется стандартная раскладка. Щёлкните по клавише, чтобы изменить её действие. Перейдите на слой 1, чтобы увидеть назначения с Fn. Демо работает без доступа к клавиатуре.\n\nПодключите проводную AK820 по USB. В разделе «О клавиатуре» появится версия. Для десяти поддерживаемых сборок beta.5, сборки Main beta.6 и прошивки 0.6.0 (Main beta.7) сразу откроется обновление. В редакторе доступна только проверенная сборка Main 0.7.0-beta.1. Перед первой правкой откройте «Раскладка → Копии и сброс» и сохраните копию."),
    ("read-write", "Reading and editing", "Чтение и редактирование",
     "On a keyboard with verified 0.7.0-beta.1 firmware, select a key or an encoder direction and choose its new action. Type to search, or choose Use a physical key and press the key. Esc returns from physical input to search. Search for KC_MCTL or 0xC1 to find Mission Control. KC_LPAD or 0xC2 selects Launchpad. Availability depends on your operating system. Use Advanced for macros, combos and key behavior. The app checks saved changes by reading them back. If a lock appears, follow the prompt on screen.\n\nUse Ctrl+Z to undo and Ctrl+Shift+Z to redo a key or knob assignment. Use Cmd on macOS. On a connected keyboard both actions write to the original layer. If the assignment has changed, read the keymap again.\n\nTo experiment without changing the keyboard, open the demo and use Layout → Offline project. Input language settings and scene assignments stay on the computer.\n\nHover over a key or knob direction to inspect the other layers. Open the change list near Undo to return to a modified assignment. Restoring one assignment is itself an edit and can write to a connected keyboard.",
     "На подключённой AK820 с прошивкой 0.7.0-beta.1 выберите клавишу или направление вращения ручки и назначьте действие. Сразу введите запрос или выберите «Нажать клавишу» и нажмите нужную клавишу. Esc вернёт фокус в поиск. Для Mission Control введите KC_MCTL или 0xC1. Для Launchpad введите KC_LPAD или 0xC2. Поддержка этих команд зависит от системы. Макросы, комбо и поведение клавиш находятся в меню «Дополнительно». Приложение повторно читает настройки и проверяет запись. Если появится запрос на разблокировку, следуйте подсказке.\n\nCtrl+Z отменяет, а Ctrl+Shift+Z повторяет назначение клавиши или ручки. На macOS используйте Cmd. На подключённой клавиатуре обе команды пишут в исходный слой. Если назначение уже изменено, прочитайте раскладку заново.\n\nЧтобы попробовать изменения без записи в клавиатуру, откройте демо и выберите «Раскладка → Офлайн-проект». Настройки языка ввода и привязка сцен к программам хранятся на компьютере.\n\nНаведите указатель на клавишу или направление энкодера, чтобы посмотреть другие слои. Откройте список изменений рядом с отменой и выберите нужное назначение. Восстановление отдельного назначения тоже считается правкой и может записать значение на подключённой клавиатуре."),
    ("key-tester", "Key tester", "Проверка клавиш",
     "Open Config → Key tester in the editor or demo. Click the test area and press a key or a combination. Check the last key, held keys and modifiers. If the physical position differs, it appears next to the key. Press Ctrl+Enter or click Close to exit.\n\nThe tester receives only events delivered to its focused area. The system can intercept shortcuts. This cannot identify the physical keyboard or distinguish an encoder from a key sending the same action. Nothing is written to the keyboard. Input is cleared on loss of focus and never saved or shared with MCP.",
     "В редакторе или демо откройте «Настройки → Проверка клавиш». Щёлкните в поле проверки. Нажмите клавишу или сочетание. В окне видны последняя клавиша, зажатые клавиши и модификаторы. Если физическая позиция отличается, она указана рядом. Для выхода нажмите Ctrl+Enter или «Закрыть».\n\nОтображаются только нажатия, которые система передаёт активному полю. Некоторые сочетания перехватывает система. Проверка не определяет, какая клавиатура отправила команду и была ли это клавиша или поворот ручки. Записи в клавиатуру нет. При потере фокуса поле очищается. Нажатия не сохраняются и не передаются в MCP."),
    ("layers-modules", "Keys, layers and encoder", "Клавиши, слои и энкодер",
     "Select one of the six layers above the keyboard. In Advanced → Key behavior → Layers, choose the default layer. It takes effect now and after restart. After a temporary DF switch, click the saved layer again to return to it. The editor keeps the layer you were viewing. The factory default is 0. For a Tap Toggle key, set the tap count in Advanced → Key behavior → Tap or hold. In the standard layout Fn activates layer 1 while held. A transparent key uses the action from the next active layer below it. An empty key sends nothing. Layers 1 and 2 together activate layer 3.\n\nClick the knob to assign its press. Select either direction to change the turn action. Turning adjusts the volume by default. Hold Fn to rewind or fast-forward. The left and right arrow keys switch the displayed layer outside text fields and dialogs.",
     "Выберите один из шести слоёв над клавиатурой. В разделе «Дополнительно → Поведение клавиш → Слои» укажите основной слой. Он включится сразу и после перезапуска. После временного переключения через DF нажмите на сохранённый слой ещё раз, чтобы вернуться к нему. В редакторе останется открытым прежний слой. По умолчанию выбран слой 0. Число нажатий для переключения слоя клавишей Tap Toggle задаётся в разделе «Дополнительно → Поведение клавиш → Удержание». В стандартной раскладке при удержании Fn включается слой 1. Прозрачная клавиша берёт действие с нижнего активного слоя, пустая ничего не отправляет. Слои 1 и 2 вместе включают слой 3.\n\nНажатие на ручку и повороты в обе стороны настраиваются отдельно. По умолчанию ручка меняет громкость, с Fn перематывает запись. Стрелками влево и вправо можно листать слои, когда курсор вне поля ввода и нет открытых диалогов."),
    ("typing-actions", "Typing shortcuts", "Возможности набора",
     "Tap a dual-role key to type a character. Hold it to use a modifier or a layer. For Caps Word, hold both Shift keys or tap left Shift twice quickly. Repeat sends the last eligible key again.\n\nAssign Alternate Repeat to a key. Press it after an arrow key to move in the opposite direction. To choose another pair, open Advanced → Alternate Repeat. Select one of eight slots, the last key and its replacement. Enable Both ways to use the pair in reverse too. You can disable a rule without clearing the pair. For Default replacement, the source may be blank. A matching rule with a blank result suppresses the built-in alternative.",
     "Короткое нажатие клавиши с двумя функциями вводит символ, удержание включает модификатор или слой. Чтобы напечатать слово заглавными буквами, зажмите обе клавиши Shift или быстро нажмите левый Shift дважды. Повтор отправляет последнюю подходящую клавишу ещё раз.\n\nНазначьте клавише альтернативный повтор. Например, нажмите её после стрелки, чтобы переместить курсор в обратном направлении. Чтобы задать свою пару, откройте «Дополнительно → Альтернативный повтор». В одной из восьми ячеек выберите последнюю клавишу и замену. Включите «В обе стороны», чтобы замена работала и в обратном направлении. Правило можно отключить, сохранив пару. Для замены по умолчанию исходную клавишу можно оставить пустой. Пустая замена при совпадении отключает встроенную подстановку."),
    ("macros-combo", "Macros and Combo", "Макросы и комбо",
     "Open Advanced → Macros, choose a slot and add actions. Assign the macro to a key. The 16 slots share 4096 bytes. Use ASCII for text. A key can run a macro on tap and activate a layer on hold.\n\nIn Advanced → Combo, pick two to four different keys and an action. Inputs can include unmodified system, media and mouse keys. Knob turns cannot trigger a combo. For example, set J and K to send Esc together. Combo and Tap Dance can also send media keys, layer actions, Caps Word and mouse keys. Outputs can include modifiers with mouse and media actions. Auto Shift changes last until restart. One Shot changes are saved. Layer Lock locks or unlocks the highest active layer. You can finish a saved row later. A combo needs at least two inputs and an action to work. All eight slots share a 40 ms interval by default. Change it in Combo or Key behavior.\n\nIn Key behavior → Timing, Macro tap delay sets how long a macro holds a key for a tap. Caps Lock in macros sets the duration of a basic Caps Lock tap. An extended Caps Lock tap uses the ordinary delay.",
     "В разделе «Дополнительно → Макросы» выберите ячейку и добавьте действия. Назначьте макрос клавише. На 16 ячеек отведено 4096 байт. Для текста используйте ASCII. Одна клавиша может запускать макрос по нажатию и включать слой при удержании.\n\nВ разделе «Дополнительно → Комбо» выберите от двух до четырёх разных клавиш и действие. Подойдут и системные, мультимедийные и мышиные клавиши без модификаторов. Поворот ручки в комбо не входит. Например, назначьте на одновременное нажатие J и K клавишу Esc. Для комбо и Tap Dance также доступны мультимедийные клавиши, действия со слоями, Caps Word и команды мыши. Команды мыши и мультимедийные действия можно сочетать с модификаторами. Переключение Auto Shift действует до перезапуска, изменение One Shot сохраняется. Layer Lock фиксирует или освобождает старший активный слой. Заполнить строку можно позже. Комбо сработает, когда в нём есть хотя бы две клавиши и действие. У всех восьми комбо общий интервал, по умолчанию 40 мс. Менять его можно в «Комбо» и «Поведении клавиш».\n\nВ разделе «Поведение клавиш → Интервалы» настройка «Нажатие в макросе» задаёт длительность короткого нажатия. Для обычной команды Caps Lock есть отдельная настройка «Caps Lock в макросе». Расширенная команда Caps Lock использует общую длительность."),
    ("lighting-palettes", "Lighting and scenes", "Подсветка и сцены",
     "Open Lighting next to Layout. On a short screen the arrow beside the path opens the lighting sections. On a narrow screen, open the layer list with Layers. On a wide screen the list sits beside the keyboard. Click the scene name in the path to close its properties.\n\nBuilt-in changes are temporary until you click Save to keyboard. The knob has no LED.\n\nIn Scenes, click a key to select its top visible layer. A swatch changes that layer’s color. To color only selected keys, click Pin color first, then choose a color. Paint base removes the selected keys from every layer after confirmation. Preview Fn shows keymap layers on screen only. Quiet hours limits brightness.\n\nIn Files, export the scene to keep editing it. Visible frame saves a static palette including effects. Open it as Base colors only and review the changes. On a verified keyboard, Start plays the scene from the computer. Stop can leave the last frame visible. Stop and restore effect returns to the preceding built-in lighting when available.",
     "Откройте «Подсветку» рядом с «Раскладкой». Если окно низкое, нажмите стрелку рядом с путём, чтобы выбрать раздел. В узком окне список слоёв открывается кнопкой «Слои», в широком он виден рядом с клавиатурой. Нажмите имя сцены в пути, чтобы закрыть свойства.\n\nНа вкладке «Эффекты» изменения действуют временно. Чтобы оставить их, нажмите «Сохранить в клавиатуре». У ручки нет светодиода.\n\nВ «Сценах» щелчок по клавише выбирает верхний видимый слой с этой клавишей. Палитра меняет цвет слоя. Чтобы покрасить только выделенные клавиши, сначала нажмите «Закрепить», затем выберите цвет. Команда «В основу…» после подтверждения уберёт выделенные клавиши из всех слоёв. «Примерить Fn» показывает слои раскладки только на экране. Ночной режим ограничивает яркость.\n\nВ разделе «Файлы» экспортируйте сцену для дальнейшего редактирования. «Видимый кадр» сохраняет готовую палитру с учётом эффектов. Откройте её как цвета основы и проверьте изменения. На проверенной клавиатуре кнопка «Включить» запускает передачу с компьютера. После остановки может остаться последний кадр. Если доступна команда «Остановить и вернуть эффект», она вернёт предыдущую встроенную подсветку."),
    ("lighting-tools", "Eyedropper and layer brush", "Пипетка и кисть слоя",
     "In Game · WASD, click W, then the eyedropper and Shift on the diagram. The WASD layer takes the color of Shift. W stays selected. Esc cancels the eyedropper. To change only W, pin it first. The palette button opens HEX and recent colors. Increase brightness above zero to sample a color.\n\nIn Layers, drag a rectangle to select keys. Use Add or Remove to brush keys into or out of a layer. Undo reverses a whole stroke. Duplicate makes a new copy above the layer.",
     "В сцене «Игра · WASD» выберите W, нажмите пипетку и щёлкните Shift на схеме. Слой WASD примет цвет Shift. Выделение останется на W. Esc отменяет выбор цвета. Если цвет нужен только для W, сначала закрепите её. Кнопка с палитрой открывает ввод HEX и недавние цвета. При нулевой яркости пипетка недоступна.\n\nВ разделе «Слои» обведите клавиши рамкой. Выберите «Добавить» или «Убрать» и проведите по клавишам. Отмена вернёт весь проход кисти. Кнопка «Дублировать» поместит копию выше текущего слоя."),
    ("lighting-library", "Library, groups and preview", "Библиотека, группы и просмотр",
     "Select keys and open Library to name a group. Save up to 16 groups and 12 scenes. A star puts a scene first. Click a scene to compare all 82 keys, then Open in editor. App rules keep their copies when a scene is removed.\n\nClick the timer. Scrub within a cycle to pause the preview, or show the selected layer over the base. This affects the visible frame. The scene file keeps every layer. Exit the single-layer view before starting playback.\n\nPolar Night and Reading Room are in the scene selector. In the timer, the two step buttons move 100 ms at a time.",
     "Выберите клавиши и откройте «Библиотеку». Задайте группе имя. Можно сохранить до 16 групп и 12 сцен. Отметьте сцену звёздочкой, чтобы поднять её в списке. Щёлкните сцену, сравните все 82 клавиши и нажмите «Открыть в редакторе». При удалении сцены у программ останутся свои копии.\n\nНажмите таймер. Переместите ползунок в пределах цикла, чтобы остановиться на кадре. Здесь же можно оставить только выбранный слой поверх основы. Файл сцены сохранит все слои. Перед передачей на клавиатуру отключите просмотр отдельного слоя.\n\n«Полярная ночь» и «Читальный зал» доступны в списке сцен. Две кнопки в таймере позволяют шагать по 100 мс."),
    ("lighting-blending", "Blending and effect options", "Смешивание и параметры эффекта",
     "Open a layer and expand Blending and effect options. Set up to three intermediate colors and their positions on the gradient. Adjust the angle, width and phase of a wave. Choose rain lanes, trail length and fade. For breathing, set attack, hold and release within one cycle.\n\nChanging the effect keeps its blend mode. Reset effect options to restore the defaults. Scenes with extra options or live input layers use file format 3. Other scenes use format 2.",
     "В свойствах слоя откройте «Смешивание и параметры эффекта». Задайте до трёх промежуточных цветов и их позиции в градиенте. Настройте угол, ширину и фазу волны. Для дождя выберите число полос, длину следа и затухание. У дыхания настройте нарастание, удержание и затухание в пределах цикла.\n\nПри смене эффекта сохраняется режим смешивания. Кнопка сброса вернёт исходные параметры. Для сцен с дополнительными параметрами или внешними источниками используется формат 3, для остальных — формат 2."),
    ("lighting-apps", "Lighting for apps and games", "Подсветка для программ и игр",
     "In Lighting → Apps, choose a running application or enter its process name. Pick Game · WASD and click Assign. From editor or Copy keeps an independent snapshot. Link scene follows the library entry. To change it for all linked apps, choose Update from editor in Library and check how many rules will change. Deleting the library entry leaves independent copies.\n\nUse In the app and Desktop to compare the two looks in the demo. On a verified keyboard, click Start and bring the game to the foreground. Switching away or closing it brings back the desktop scene. If the active app cannot be identified, the desktop scene stays on. Up to 16 apps can have assignments.\n\nOn GNOME Wayland, open Set up GNOME in Apps to enable window detection. Read which window details the extension shares before installing it.",
     "Откройте «Подсветка → Программы». Выберите запущенную программу или введите имя процесса. Выберите «Игра · WASD» и нажмите «Назначить». Варианты «Из редактора» и «Копия» сохраняют независимую копию. «Связать со сценой» подключает программу к сцене из библиотеки. Чтобы изменить её для всех связанных программ, нажмите «Обновить из редактора» в библиотеке и проверьте число затронутых правил. После удаления сцены у программ останутся независимые копии.\n\nВ демо сравните варианты «В программе» и «Рабочий стол». На проверенной клавиатуре нажмите «Включить» и перейдите в игру. Если свернуть игру, закрыть её или перейти в другое окно, вернётся обычная сцена. Она же останется, если система не сообщит активное окно. Можно настроить до 16 программ.\n\nВ GNOME на Wayland откройте «Настроить GNOME» в разделе «Программы». Перед установкой прочтите, какие сведения об окнах передаёт расширение."),
    ("lighting-mixed", "Mix music, OpenRGB and effects", "Музыка, OpenRGB и эффекты",
     "Choose Music + OpenRGB in Scenes. F1–F12 show a spectrum, Space follows the bass, the arrows take OpenRGB colors and other keys keep ordinary effects. Use masks to move each source to other keys. No input leaves the lower layers visible.\n\nThe preview uses simulated values. On a verified keyboard, confirm the requested system audio and local port before starting live playback. When switching by application, the request covers the desktop and all assigned scenes. Stop playback to release the sources. The demo never starts them.",
     "В «Сценах» выберите «Музыка + OpenRGB». На F1–F12 появится спектр, пробел реагирует на бас, стрелки получают цвета из OpenRGB. На остальных клавишах остаются обычные эффекты. Маски позволяют перенести источники на другие клавиши. Если данных нет, видны нижние слои.\n\nДля предпросмотра используются тестовые данные. Перед запуском на проверенной клавиатуре подтвердите доступ к системному звуку и локальному порту. При переключении по программам запрос учитывает рабочий стол и все назначенные сцены. Остановка освобождает источники. В демо они не запускаются."),
    ("lighting-music", "Music and system audio", "Музыка и светомузыка",
     "Open Lighting → Music. Choose a pattern and colors. Use the test signal to adjust the preview. For sharper beats, reduce smoothing. If the bars barely move, turn on auto gain or increase sensitivity.\n\nStart uses the computer’s audio output through CAVA on supported systems. Stop ends capture. Audio stays on the computer and is never recorded. The demo always uses a test signal.",
     "Откройте «Подсветка → Музыка». Выберите рисунок и цвета. Посмотрите результат на тестовом сигнале. Чтобы подсветка чётче реагировала на удары, уменьшите сглаживание. Если полосы почти не двигаются, включите автоусиление или увеличьте чувствительность.\n\nКнопка «Включить» подключает системный звук через CAVA на поддерживаемых системах. «Остановить» завершает захват. Звук остаётся на компьютере и не записывается. В демо всегда используется тестовый сигнал."),
    ("lighting-openrgb", "Receive colors from OpenRGB clients", "Цвета из других программ через OpenRGB",
     "In Lighting → OpenRGB, select the port and click Receive colors. In the OpenRGB SDK client on this computer, enter the address and port shown. One client at a time can set the whole keyboard or individual LEDs. Stop closes the connection and the port.\n\nIn the demo, choose Whole keyboard or Single key to try a color. The demo does not open a port.",
     "Откройте «Подсветка → OpenRGB», выберите порт и нажмите «Принимать цвета». Укажите показанные адрес и порт в программе с поддержкой OpenRGB SDK на этом компьютере. Одновременно подключается одна программа. Она может задать цвета всей клавиатуры или отдельных клавиш. Кнопка «Остановить» закрывает соединение и порт.\n\nВ демо можно выбрать «Вся клавиатура» или «Одна клавиша» и попробовать передачу цвета без открытия порта."),
    ("offline-projects", "Local projects", "Локальные проекты",
     "Open Layout → Offline project in the demo. Use Save to create a new .ak820project.json file. Choose a fresh name each time. Use Open to return to the saved layout. Undo is available after loading a project.\n\nA local project holds the keymap, encoder directions, macros, advanced actions and key behavior. The editor accepts only matching version 4 projects. Keep the file private if it contains personal macros. RGB scenes use separate files.\n\nThe demo keeps lighting edits in memory. Export the complete scene as JSON or use Export settings to include the library, groups, application rules and music settings. Rules can include local paths. On exit, saving the project alone leaves changed desktop lighting unsaved.",
     "В демо откройте «Раскладка → Офлайн-проект». Нажмите «Сохранить» и укажите новое имя файла .ak820project.json. Чтобы вернуться к работе, нажмите «Открыть». Загрузку проекта можно отменить.\n\nПроект содержит раскладку, действия ручки, макросы, дополнительные действия и настройки поведения клавиш. Редактор открывает только подходящие проекты версии 4. Если в файле есть личные макросы, храните его в надёжном месте. Для сцен RGB используются отдельные файлы.\n\nВ демо подсветка хранится в памяти до выхода. Экспортируйте целую сцену в JSON или нажмите «Экспорт настроек», чтобы сохранить также библиотеку, группы, правила программ и параметры музыки. В правилах могут быть пути к файлам. Сохранение проекта при выходе не сохраняет изменения подсветки на ПК."),
    ("firmware-files", "Firmware files", "Файлы прошивки",
     "About the keyboard checks which firmware matches the device. Renaming a file or choosing a similar image cannot enable installation. The app does not offer a file picker for firmware.",
     "Приложение проверяет, какая прошивка подходит именно этой клавиатуре. Результат виден в разделе «О клавиатуре». Переименование файла не изменит результат проверки. Выбирать файл прошивки вручную не требуется."),
    ("backups-restore", "Backup and restore", "Резервная копия и восстановление",
     "Open Layout → Backups and reset. Save backup reads and checks the keyboard settings. Choose a copy from the list or open its manifest.json, then select Restore backup. Keep the whole folder private. It can contain your macros and keyboard memory.\n\nReset keyboard returns keys, encoder, advanced actions and lighting to factory settings and clears all 16 saved macros. The firmware version stays the same. Before a reset or restore the app saves a copy of the current settings. Wait for the prompt, then hold Esc and left Ctrl together for three seconds. Keep the cable connected until verification finishes. Only matching backups can be restored.\n\nIf a macro upload was interrupted, choose Clear macros. This saves the memory snapshot and clears only the disabled macros after a new hold. To restore them, use an earlier backup.",
     "Откройте «Раскладка → Копии и сброс». Кнопка «Сохранить копию» читает и проверяет настройки клавиатуры. Для восстановления выберите копию из списка или откройте её файл manifest.json и нажмите «Восстановить копию». Храните папку целиком и не отправляйте её другим людям. В ней могут быть личные макросы и данные из памяти клавиатуры.\n\nКнопка «Сбросить настройки» возвращает заводские назначения клавиш и энкодера, дополнительные действия и подсветку, очищает все 16 макросов. Версия прошивки остаётся прежней. Перед сбросом и восстановлением приложение сохраняет текущие настройки. Дождитесь подсказки и удерживайте Esc и левый Ctrl вместе три секунды. Не отключайте кабель до конца проверки. Для восстановления годятся только совместимые копии.\n\nЕсли запись макросов прервалась, нажмите «Очистить макросы». Приложение сохранит снимок памяти и после нового удержания клавиш очистит только отключённые макросы. Чтобы вернуть их, понадобится более ранняя копия."),
    ("firmware-install-recovery", "Updating the firmware", "Обновление прошивки",
     "For a wired AK820 with its original firmware, choose Install firmware on the connection screen. Choose Save original firmware as… or Continue without a copy. Returning to factory firmware requires this keyboard’s original file. Review the target and choose Install and reset settings. Keep the keyboard connected through verification.\n\nThe app checks for firmware updates when you connect and once a day. Open Layout → About the keyboard to see the current version and what will happen to your settings. You can install the bundled 0.7.0-beta.1 Main offline from the ten supported beta.5 builds, beta.6 Main or 0.6.0 (beta.7 Main). There is no backward compatibility. Keyboard settings will be reset. You cannot restore backups from the previous firmware. Projects and the input language indicator settings on this computer stay in place. Check the Editor row before installing a newer version. If you see Editor and later updates, update the app before editing settings or installing the next firmware release.\n\nClick Update firmware. For a reset, choose Save settings as… or Continue without a copy. The local JSON report helps you or an agent recreate compatible settings manually. Macros may contain private text. Wait for the prompt, then hold Esc and left Ctrl together for three seconds. If either key is down already, release both first. Keep the keyboard connected until verification finishes. Cancel is available until the loader takes over. A previous unlock does not confirm the update.",
     "Для проводной AK820 с заводской прошивкой на экране подключения нажмите «Установить прошивку». Выберите «Сохранить заводскую прошивку как…» или «Продолжить без копии». Для возврата понадобится оригинал с этой клавиатуры. Проверьте версию и нажмите «Установить и сбросить настройки». Не отсоединяйте клавиатуру до конца проверки.\n\nПриложение ищет обновления прошивки при подключении и раз в сутки. В разделе «Раскладка → О клавиатуре» видно, какая версия установлена и что будет с настройками. С десяти поддерживаемых сборок beta.5, сборки Main beta.6 и прошивки 0.6.0 (Main beta.7) можно перейти на встроенную прошивку 0.7.0-beta.1 без сети. Нет обратной совместимости. Настройки клавиатуры будут сброшены. Восстановить копии с предыдущей прошивки нельзя. Проекты и настройки индикатора языка на компьютере сохранятся. Перед установкой новой прошивки проверьте строку «Редактор». Если указано «Редактор и обновления», обновите приложение перед изменением настроек или следующим обновлением прошивки.\n\nНажмите «Обновить прошивку». Перед сбросом выберите «Сохранить настройки как…» или «Продолжить без копии». По локальному отчёту JSON вы или агент сможете воссоздать совместимые настройки вручную. В макросах может быть личный текст. Дождитесь подсказки и удерживайте Esc и левый Ctrl вместе три секунды. Если клавиши уже нажаты, сначала отпустите их. Не отключайте клавиатуру до конца проверки. Отменить обновление прошивки можно до передачи управления загрузчику. Предыдущая разблокировка не засчитывается."),
    ("os-layout-helper", "Input language indicator", "Индикатор языка ввода",
     "Open Config → Input language. Switch between English and Russian and watch the first row. If it changes, enable the OS light. Try off for English and breathing for Russian. The app follows the system input language while running. The C and W lights work independently.\n\nIf the first row says Unavailable, check which language is active. The app needs a supported system source. On Linux, use X11, KDE, GNOME with IBus, Sway or Hyprland. On Sway, check that all keyboards use the same language. On Hyprland, check the main keyboard. Other languages leave the keyboard in control. Without updates, the keyboard resumes control within three seconds.",
     "Откройте «Настройки → Язык ввода». Переключитесь между английским и русским и проверьте первую строку. Если язык меняется, включите индикатор OS. Например, для английского оставьте его погашенным, для русского выберите пульсацию. Помощник отслеживает язык, пока приложение работает. Индикаторы C и W работают независимо.\n\nЕсли в первой строке «Недоступен», проверьте текущий язык и сеанс системы. В Linux доступны X11, KDE, GNOME с IBus, Sway и Hyprland. В Sway проверьте, что на всех клавиатурах выбран один язык. В Hyprland проверьте основную клавиатуру. При выборе другого языка индикатором управляет клавиатура. Когда приложение перестаёт передавать язык, клавиатура снова управляет индикатором через три секунды."),
    ("application-settings-updates", "Application settings", "Настройки приложения",
     "Open Config → App settings to change the interface language, theme or scale. Config → Input language controls the OS light independently of the interface language. F1 opens this help. Use the search field to find a function in the current language.",
     "Откройте «Настройки → Настройки приложения», чтобы выбрать язык интерфейса, тему и масштаб. В разделе «Настройки → Язык ввода» отдельно настраивается индикатор OS. Клавиша F1 открывает эту справку. Введите название функции в строке поиска."),
    ("preferences-transfer", "Transfer app settings", "Перенос настроек приложения",
     "Choose Config → App settings → Export settings and save a new .entsettings file. This file includes RGB scenes and app rules, which may contain paths. Keep it private. Stop playback before choosing Import settings. Import the automatic copy shown in the report to undo the change. Use Layout → Backups and reset for keyboard settings. To practice a key assignment, choose Interactive tour → Show tour in App settings.",
     "В разделе «Настройки → Настройки приложения» нажмите «Экспорт настроек». Укажите новое имя с окончанием .entsettings. В файл войдут сцены RGB и правила с путями к программам. Храните его в надёжном месте. Перед импортом остановите воспроизведение подсветки. Для отмены импортируйте копию, указанную в отчёте. Настройки клавиатуры сохраняются в разделе «Раскладка → Копии и сброс». Чтобы потренироваться назначать клавиши, выберите «Интерактивный тур → Показать тур» в настройках приложения."),
    ("technical-report", "Technical report", "Технический отчёт",
     "Open Technical report next to an error, or go to Config → App settings → Troubleshooting. Review the versions, checks and operation status. Copy the text or save a new JSON file. The report excludes key assignments, macros, names, personal paths, input events and log contents.\n\nReport an issue opens a blank GitHub form. You choose whether to attach the report and submit it. The separate diagnostics log and copied error text can contain private details.",
     "Откройте «Технический отчёт» рядом с ошибкой или в разделе «Настройки → Настройки приложения → Устранение неполадок». Проверьте версии, результаты проверок и этап операции. Скопируйте текст или сохраните новый файл JSON. В отчёт не попадают назначения клавиш, макросы, имена, личные пути, нажатия и содержимое журнала.\n\nСсылка «Сообщить об ошибке» открывает пустую форму GitHub. Прикрепить отчёт и отправить сообщение можно только вручную. В отдельном журнале диагностики и тексте ошибки могут быть личные сведения."),
    ("connection-read-errors", "Connection and read errors", "Подключение и ошибки чтения",
     "Check the USB cable and select the keyboard again. If a read fails or times out, stop the operation and inspect the message. An unknown identity cannot be treated as a supported device.",
     "Проверьте USB-кабель и снова выберите клавиатуру. При ошибке или тайм-ауте чтения остановите операцию и изучите сообщение. Неизвестное устройство нельзя считать поддерживаемым."),
    ("troubleshooting-recovery", "Troubleshooting", "Решение проблем",
     "If an operation reports a storage fault or mismatched readback, stop. Do not blindly retry, reset or restore. Offline results do not prove physical behavior.",
     "При ошибке хранилища или несовпадении проверочного чтения остановитесь. Не повторяйте операцию, не сбрасывайте и не восстанавливайте устройство вслепую. Офлайн-проверки не подтверждают работу на устройстве."),
    ("key-swaps", "Key swaps", "Замены клавиш",
     "In Config → Key swaps and NKRO, open Keys to swap Esc with the grave accent key or Backspace with backslash. To use Caps Lock as an extra Ctrl without losing the original Ctrl, select Caps Lock acts as Ctrl. To exchange their functions instead, use Left Ctrl ↔ Caps Lock.\n\nIn Modifiers, you can swap Alt or Ctrl with Win separately on each side or disable Win / Command. These settings survive a restart.",
     "В разделе «Настройки → Замены клавиш и NKRO» откройте «Клавиши». Можно поменять местами Esc и клавишу обратной кавычки или Backspace и обратную косую черту. Для второго Ctrl выберите «Caps Lock работает как Ctrl». Чтобы поменять функции клавиш местами, выберите «Левый Ctrl ↔ Caps Lock».\n\nНа вкладке «Модификаторы» можно поменять Alt или Ctrl с Win отдельно слева и справа или отключить Win / Command. Замены сохраняются после перезапуска."),
    ("feature-nkro", "NKRO reports", "Отчёты NKRO",
     "NKRO allows more simultaneous keys when the host supports it. Boot protocol uses 6KRO. See NKRO control for switching during a session.",
     "NKRO позволяет передавать больше одновременных нажатий, если компьютер поддерживает этот режим. Boot-протокол использует 6KRO. Переключение описано в теме «Управление NKRO»."),
    ("feature-grave-escape", "Grave Escape", "Grave Escape",
     "Assign Grave Escape to a physical key. It sends Esc normally and Grave with Shift or GUI by default. To change the modifier rules, open Advanced → Key behavior → Esc and Caps. The input language determines the printed character.",
     "Назначьте Grave Escape обычной клавише. По умолчанию она отправляет Esc, а с Shift или GUI — обратную кавычку. Правила для модификаторов меняются в разделе «Дополнительно → Поведение клавиш → Esc и Caps». Итоговый символ зависит от языка ввода."),
    ("feature-vialrgb-direct", "Direct colors", "Цвета Direct",
     "Direct carries a complete frame of 82 HSV colors in temporary memory. Brightness is capped at 160. Reading the palette leaves the current effect as it is. Save a palette to keep the colors on your computer. A palette captures one frame. A scene also includes the layers and animation.",
     "В режиме Direct компьютер передаёт сразу 82 цвета HSV. Верхняя граница яркости — 160. Кадр хранится во временной памяти. При чтении палитры текущий эффект продолжает работать. Чтобы оставить цвета на компьютере, сохраните палитру. В ней будет один кадр. Сцена сохраняет также слои и анимацию."),
    ("feature-tap-dance", "Tap Dance", "Tap Dance",
     "In Advanced → Tap Dance, choose one of eight entries and assign supported actions for taps, holds or repeated taps. Assign the entry to a key or a direction on the knob. Turning the knob one or two steps in that direction counts as a single or double tap. If a tap triggers a hold, increase the interval. Start with 200 ms. At 10 ms a normal press may outlast the interval.",
     "В разделе «Дополнительно → Tap Dance» выберите одну из восьми записей и задайте доступные действия для нажатия, удержания и повторных нажатий. Назначьте запись клавише или одному из направлений поворота ручки. Один или два шага в этом направлении срабатывают как одиночное или двойное нажатие. Если вместо короткого нажатия срабатывает удержание, увеличьте интервал. Начните с 200 мс. При интервале 10 мс даже обычное нажатие может длиться дольше."),
    ("feature-key-overrides", "Key Overrides", "Переопределения клавиш",
     "In Advanced → Key Overrides choose one of eight slots. Pick the original key on the left and its replacement on the right, then choose the layers and required modifiers. For example, replace Backspace with Delete while Shift is held.",
     "Откройте «Дополнительно → Переопределения клавиш» и выберите одну из восьми ячеек. Слева укажите исходную клавишу, справа замену. Выберите слои и нужные модификаторы. Например, при зажатом Shift можно заменить Backspace на Delete."),
    ("feature-qmk-settings", "Key behavior and timing", "Поведение клавиш и интервалы",
     "Open Advanced → Key behavior. The default intervals are 40 ms for Combo, 200 ms for tap or hold, 175 ms for Auto Shift and 300 ms for Leader. A zero Combo interval leaves no waiting window.\n\nIn Tap or hold, choose when another key counts as a hold. Permissive Hold waits for the second key to be released. Hold On Other Key Press acts as soon as it goes down. Flow Tap favors typing and uses at most 500 ms. Quick repeat sends another tap when you quickly press the same key again. A zero value disables the corresponding shortcut. Esc and Caps controls the language for Caps Word. It does not change the computer’s input language. The keyboard saves 26 standard Vial settings and four AK820 settings. These are the Caps Word language, Leader timeout, default layer and whether One Shot is enabled.",
     "Откройте «Дополнительно → Поведение клавиш». По умолчанию интервал для комбо составляет 40 мс, порог удержания 200 мс, задержка Auto Shift 175 мс, время ожидания Leader 300 мс. При нулевом интервале комбо клавиатура не ждёт следующего нажатия.\n\nНа вкладке «Удержание» выберите, как учитывать вторую клавишу. Permissive Hold ждёт её отпускания, Hold On Other Key Press срабатывает при нажатии. Flow Tap помогает при быстрой печати и учитывает не более 500 мс. «Быстрый повтор» повторяет короткое нажатие, если сразу нажать ту же клавишу ещё раз. Ноль отключает соответствующую функцию. На вкладке «Esc и Caps» выбирается язык Caps Word. Раскладка компьютера при этом не меняется. Вместе с 26 стандартными настройками Vial клавиатура сохраняет четыре настройки AK820. Это язык Caps Word, время ожидания Leader, основной слой и состояние One Shot."),
    ("feature-mac-pc", "Mac/PC mode", "Режим Mac/PC",
     "Assign the Mac/PC action to a key to swap left and right Alt/GUI mappings for the session. It does not detect the computer, change the function row or reproduce a complete Mac layout.",
     "Назначьте клавише действие Mac/PC для обмена левых и правых Alt/GUI в текущем сеансе. Режим не определяет компьютер, не меняет ряд функциональных клавиш и не воспроизводит полную раскладку Mac."),
    ("feature-os-indicators", "OS indicator", "Индикатор OS",
     "Open Config → Input language and enable the indicator. Choose its behavior for English and Russian. The application supplies the language; the keyboard does not detect it. Without updates the temporary override expires after three seconds.",
     "Откройте «Настройки → Язык ввода» и включите индикатор. Выберите его поведение для английского и русского языка. Язык сообщает приложение; клавиатура сама его не определяет. Без обновлений временное управление истекает через три секунды."),
    ("feature-leader", "Leader", "Leader",
     "Assign Leader to a physical key. Press it, then one basic selector within 300 ms by default to run a saved Vial macro. For example, Leader then 1 runs macro 0; 1–9 select macros 0–8, 0 selects 9, and A–F select 10–15. Keypad digits work like the number row. F1–F16 select macros 0–15 in order. It uses one prefix and one selector; an encoder or virtual action cannot be the prefix.",
     "Назначьте Leader физической клавише. Нажмите её, затем одну обычную клавишу выбора в течение 300 мс по умолчанию, чтобы запустить сохранённый макрос Vial. Например, Leader затем 1 запускает макрос 0; 1–9 выбирают макросы 0–8, 0 выбирает 9, A–F — 10–15. Цифры на цифровом блоке работают так же, как в верхнем ряду. F1–F16 выбирают по порядку макросы 0–15. Используются один префикс и одна клавиша выбора; энкодер и виртуальное действие не могут быть префиксом."),
    ("feature-nkro-control", "NKRO control", "Управление NKRO",
     "In Config → Key swaps and NKRO, set the report mode to use after restart. NK_ON, NK_OFF and NK_TOGG change it for the current session. Switching modes clears held keys and pending actions.",
     "В разделе «Настройки → Замены клавиш и NKRO» выберите режим после перезапуска. Действия NK_ON, NK_OFF и NK_TOGG переключают его на время сеанса. При переключении клавиатура отпускает нажатые клавиши и отменяет ожидающие действия."),
    ("feature-one-shot", "One Shot modifiers and layers", "Одноразовые модификаторы и слои One Shot",
     "Tap a One Shot modifier or layer, then press the key that needs it. Five quick taps lock the modifier or layer. Tap again to unlock. In Advanced → Key behavior → Layers, turn One Shot on or off and change the tap count and the timeout for unused selections. The default timeout is 5 seconds. Set it to zero to wait indefinitely. OS_ON, OS_OFF and OS_TOGG save the enabled state.",
     "Нажмите и отпустите модификатор или слой One Shot. Он сработает для следующей клавиши. Пять быстрых нажатий закрепляют его, ещё одно снимает фиксацию. В разделе «Дополнительно → Поведение клавиш → Слои» можно включить или выключить One Shot, изменить число нажатий и время ожидания. По умолчанию это 5 секунд. Ноль отключает таймер. Команды OS_ON, OS_OFF и OS_TOGG сохраняют выбранное состояние One Shot."),
    ("feature-space-cadet", "Space Cadet", "Space Cadet",
     "Assign Space Cadet to type a parenthesis on tap and use Shift, Ctrl or Alt on hold. SC_SENT sends Enter on tap and right Shift on hold. The parentheses use Shift+9 and Shift+0, so the characters depend on your input language.",
     "Назначьте Space Cadet, чтобы нажатие вводило скобку, а удержание включало Shift, Ctrl или Alt. SC_SENT отправляет Enter по нажатию и правый Shift при удержании. Для скобок используются Shift+9 и Shift+0, поэтому результат зависит от раскладки компьютера."),
    ("feature-mouse-keys", "Mouse Keys", "Управление мышью с клавиатуры",
     "Assign movement, scrolling, mouse buttons or acceleration to keys. Hold a movement key to move the pointer. In Config → Mouse keys adjust the delay, repeat interval, speed and acceleration separately for the pointer and the wheel.",
     "Назначьте клавишам движение указателя, прокрутку, кнопки мыши или ускорение. Для непрерывного движения держите клавишу нажатой. В разделе «Настройки → Клавиши мыши» отдельно настройте задержку, интервал повтора, скорость и ускорение указателя и прокрутки."),
    ("feature-auto-shift", "Auto Shift", "Auto Shift",
     "Auto Shift starts off. To try it, open Advanced → Key behavior → Auto Shift. Enable Shift on hold and select letters, the number row or the Tab and symbols group. By default, holding a selected key for 175 ms types its shifted character. With modifiers extends this behavior to shortcuts.\n\nKey repeat lets you hold a key to repeat it. For one character per hold, also enable Single tap on hold. To repeat that character, quickly press the key again and hold.\n\nAS_ON, AS_OFF and AS_TOGG switch Auto Shift until restart. You can also assign them to knob turns. AS_DOWN and AS_UP adjust the Auto Shift timeout. DT_DOWN and DT_UP adjust the tapping term. AS_RPT and DT_PRNT type the respective values into the active window. Open How to set up Auto Shift and vary the hold time in the example. It shows the result for a letter, a number or a symbol without sending keystrokes or editing the settings.",
     "По умолчанию Auto Shift выключен. Откройте «Дополнительно → Поведение клавиш → Auto Shift». Включите «Shift при удержании» и выберите буквы, цифровой ряд или группу «Tab и знаки». Удерживайте клавишу 175 мс, чтобы ввести символ с Shift. Порог можно изменить. Переключатель «С модификаторами» добавит такое же поведение в сочетаниях клавиш.\n\n«Автоповтор» позволяет повторять символ удержанием. Если нужен один символ, дополнительно включите «Один раз при удержании». Для повтора сразу нажмите ту же клавишу ещё раз и удерживайте.\n\nAS_ON, AS_OFF и AS_TOGG переключают Auto Shift до перезапуска клавиатуры. Их можно назначить и на повороты ручки. AS_DOWN и AS_UP меняют задержку Auto Shift, DT_DOWN и DT_UP — порог удержания. AS_RPT и DT_PRNT печатают соответствующие значения в активном окне. В разделе «Как настроить Auto Shift» измените длительность нажатия в примере. Он покажет результат для буквы, цифры или знака без ввода текста и изменения настроек."),
    ("feature-gui-lock", "GUI lock", "Блокировка GUI",
     "Assign GUI lock to a key and use it to suppress or restore GUI modifier output for the session. The W indicator pulses while locked unless a higher layer takes priority. It starts unlocked.",
     "Назначьте клавише блокировку GUI и используйте её для отключения или возврата модификатора GUI на время сеанса. При блокировке индикатор W пульсирует, если его не перекрывает более высокий слой. Изначально блокировка выключена."),
    ("feature-ctrl-gui-swap", "Ctrl/GUI swap", "Обмен Ctrl и GUI",
     "To keep a swap after restart, open Config → Key swaps and NKRO → Modifiers. You can swap Ctrl and GUI separately on the left and right. The Ctrl/GUI swap key changes both sides for the current session.",
     "Чтобы сохранить замену после перезапуска, откройте «Настройки → Замены клавиш и NKRO → Модификаторы». Поменяйте Ctrl и GUI местами слева или справа. Действие Ctrl/GUI меняет их с обеих сторон на время сеанса."),
    ("feature-dynamic-macros", "Dynamic Macros", "Временные макросы",
     "Assign the Dynamic Macro record, stop and play actions to keys. Use DM_REC1 or DM_REC2 to start, DM_RSTP to stop, and DM_PLY1 or DM_PLY2 to play. Starting a recording replaces that slot. Both slots share room for 255 completed taps in RAM. Restarting clears both recordings. These are separate from the 16 saved Vial macros.",
     "Назначьте клавишам запись, остановку и воспроизведение Dynamic Macro. DM_REC1 или DM_REC2 начинает запись, DM_RSTP останавливает её, DM_PLY1 или DM_PLY2 воспроизводит. Новая запись заменяет содержимое выбранной ячейки. В оперативной памяти на обе записи отведено 255 завершённых нажатий. Перезапуск очищает обе записи. Они не связаны с 16 сохранёнными макросами Vial."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_search_skips_indexing_for_empty_queries_and_preserves_order() {
        for ru in [true, false] {
            let content = build_topics(ru);
            assert_eq!(matching_topics(&content, "  \n"), (0..content.len()).collect::<Vec<_>>());
            assert!(content.iter().all(|topic| topic.search_text.get().is_none()));
            for query in ["SHIFT", "Auto Shift", "КЛАВИШИ", "  КЛАВИШИ\tShift", "основная"] {
                let expected = content.iter().enumerate().filter_map(|(i, topic)| {
                    let text = format!("{}\n{}", topic.title, topic.body).to_lowercase();
                    query.split_whitespace().all(|word| text.contains(&word.to_lowercase())).then_some(i)
                }).collect::<Vec<_>>();
                assert_eq!(matching_topics(&content, query), expected);
            }
        }
    }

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
            assert!(all.contains("beta.5") && all.contains("beta.7"));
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
            (
                "Key swaps Caps Lock",
                "Замены клавиш Caps Lock",
                "key-swaps",
            ),
            (
                "Vial One Shot Leader",
                "Vial One Shot Leader",
                "feature-qmk-settings",
            ),
            (
                "Interactive tour",
                "Интерактивный тур",
                "preferences-transfer",
            ),
            ("Game WASD", "Игра WASD", "lighting-apps"),
            ("Preview Fn", "Примерить Fn", "lighting-palettes"),
            ("Music OpenRGB Space", "Музыка OpenRGB пробел", "lighting-mixed"),
            ("Link scene", "Связать со сценой", "lighting-apps"),
            ("Reading Room", "Читальный зал", "lighting-library"),
            ("Eyedropper HEX", "Пипетка HEX", "lighting-tools"),
            ("Library groups", "Библиотека группы", "lighting-library"),
            ("Blending wave", "Смешивание волны", "lighting-blending"),
            ("Ctrl+Shift+Z", "Ctrl+Shift+Z", "read-write"),
            ("Visible frame", "Видимый кадр", "lighting-palettes"),
            ("Use a physical key", "Нажать клавишу", "read-write"),
            ("Esc and Caps.", "Esc и Caps»", "feature-grave-escape"),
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
            for limit in [
                "4096",
                "175",
                "300",
                "82",
                "beta.6",
                "beta.7",
                "Permissive Hold",
                "OS_TOGG",
                "Flow Tap",
            ] {
                assert!(all.contains(limit));
            }
            assert!(!all.contains("8192"));
        }
    }
}
