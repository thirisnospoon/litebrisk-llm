//! Russian. Sorted by the English phrase; forms of a count are one|few|many.

pub(super) const PHRASES: super::Table = &[
    (" (fastest)", " (быстрее всего)"),
    (
        " It could not be saved.",
        " Результат не удалось сохранить.",
    ),
    (
        " The graphics card borrows from the same memory, so this covers it too.",
        " Видеокарта берёт память оттуда же, поэтому предел действует и на неё.",
    ),
    (
        " The graphics card's own memory comes on top.",
        " Собственная память видеокарты считается сверх этого.",
    ),
    (
        " The helper could not be loaded with it, so it runs alone until the app restarts.",
        " Помощник не загрузился вместе с ней, поэтому до перезапуска приложения она работает одна.",
    ),
    (
        " This computer has driver {driver}: update it from nvidia.com first.",
        " На этом компьютере драйвер {driver}: сначала обновите его с nvidia.com.",
    ),
    (" and ", " и "),
    (
        "! Runs with reduced settings",
        "! Работает с урезанными настройками",
    ),
    (
        ", {share}% of the helper's guesses kept",
        ", принято {share}% догадок помощника",
    ),
    (
        ". Runs on the processor: the graphics card could not load it",
        ". Работает на процессоре: видеокарта не смогла её загрузить",
    ),
    (
        ". Unloads after 30 min without a message",
        ". Выгрузится через 30 мин без сообщений",
    ),
    ("4B to 8B", "От 4B до 8B"),
    ("9B to 20B", "От 9B до 20B"),
    ("? Unknown", "? Неизвестно"),
    (
        "A file llama.cpp needs could not be loaded. Installing llama.cpp again usually fixes this.",
        "Не удалось загрузить файл, который нужен llama.cpp. Обычно помогает установить llama.cpp заново.",
    ),
    (
        "A message can carry {images} images and {documents} documents.",
        "К сообщению можно приложить изображений: {images}, документов: {documents}.",
    ),
    (
        "A message can carry {n} documents.",
        "К сообщению можно приложить {n} документ.|К сообщению можно приложить {n} документа.|К сообщению можно приложить {n} документов.",
    ),
    (
        "A message can carry {n} images.",
        "К сообщению можно приложить {n} изображение.|К сообщению можно приложить {n} изображения.|К сообщению можно приложить {n} изображений.",
    ),
    ("A model does not run", "Модель не запускается"),
    (
        "A model is downloading. Wait for it to finish or pause it first.",
        "Модель скачивается. Дождитесь конца или поставьте загрузку на паузу.",
    ),
    (
        "A reply is being written. Find the fastest settings when it is done.",
        "Модель пишет ответ. Запустите подбор, когда она закончит.",
    ),
    (
        "A reply is being written. Stop it or wait for it first.",
        "Модель пишет ответ. Остановите его или дождитесь конца.",
    ),
    (
        "A request for another model loads it, unless a reply is being written. Requests that name no model use the loaded one.",
        "Запрос к другой модели загружает её, если сейчас не пишется ответ. Запросы без имени модели идут к загруженной.",
    ),
    ("A short look first: fast.", "Думает недолго: быстро."),
    ("About", "О программе"),
    (
        "Above this line the model sees only your messages, shortened and without documents.",
        "Выше этой линии модель видит только ваши сообщения, сокращённые и без документов.",
    ),
    ("Add a model file", "Добавить файл модели"),
    ("Add a server", "Добавить сервер"),
    ("Add a token", "Добавить токен"),
    ("Add instructions", "Добавить указания"),
    ("Add server", "Добавить сервер"),
    ("Address", "Адрес"),
    ("Advanced", "Дополнительно"),
    (
        "Already have a model file? It stays where it is.",
        "Уже есть файл модели? Он останется на своём месте.",
    ),
    (
        "An image of this message is missing from the data folder. Edit the message and attach it again.",
        "Изображения из этого сообщения нет в папке данных. Измените сообщение и приложите его снова.",
    ),
    (
        "An update is already being checked or downloaded",
        "Обновление уже проверяется или скачивается",
    ),
    (
        "An update is downloading. Wait for it to finish first.",
        "Скачивается обновление. Сначала дождитесь конца.",
    ),
    ("Animations", "Анимации"),
    (
        "Another copy of Litebrisk LLM is installing an update. Try again when it is done.",
        "Обновление устанавливает другая копия Litebrisk LLM. Попробуйте снова, когда она закончит.",
    ),
    (
        "Another model is being measured. One at a time.",
        "Сейчас измеряется другая модель. Только по одной.",
    ),
    (
        "Another model is downloading. This one goes into the queue.",
        "Сейчас скачивается другая модель. Эта встанет в очередь.",
    ),
    (
        "Another program took the port llama.cpp was given. Send your message again.",
        "Порт, выданный llama.cpp, заняла другая программа. Отправьте сообщение ещё раз.",
    ),
    (
        "Another program uses {keys}. Choose other keys in Settings > General.",
        "Сочетание {keys} занято другой программой. Выберите другое в Настройки > Общие.",
    ),
    (
        "Another window of Litebrisk LLM is using the data folder {folder}.",
        "Папку данных {folder} использует другое окно Litebrisk LLM.",
    ),
    (
        "Answer on port 11434, without a key",
        "Отвечать на порту 11434 без ключа",
    ),
    ("Answers at once.", "Отвечает сразу."),
    (
        "Any program on this computer can use your models through it, without asking. Web pages cannot. It answers with the models in My models only: it cannot download, change or delete them, and it sees no chats.",
        "Через него любая программа на этом компьютере может пользоваться вашими моделями без спроса. Веб-страницы не могут. Он отвечает только моделями из раздела «Мои модели»: не может скачивать, менять и удалять их и не видит чаты.",
    ),
    ("Any size", "Любой размер"),
    ("Appearance", "Внешний вид"),
    (
        "Ask anything, or / for saved prompts",
        "Спросите что угодно или введите / для заготовок",
    ),
    (
        "Asking Hugging Face whether the token works",
        "Спрашиваем Hugging Face, работает ли токен",
    ),
    (
        "Asking the server for its models",
        "Запрашиваем у сервера список моделей",
    ),
    (
        "Asking the server with this key",
        "Обращаемся к серверу с этим ключом",
    ),
    ("At reading pace", "В темпе чтения"),
    ("Attach", "Приложить"),
    (
        "Attach documents: text, PDF or Word. This model does not read images.",
        "Приложить документы: текст, PDF или Word. Изображения эта модель не читает.",
    ),
    (
        "Attach images or documents: text, PDF or Word",
        "Приложить изображения или документы: текст, PDF или Word",
    ),
    ("Automatic", "Автоматически"),
    ("Automatic ({size})", "Автоматически ({size})"),
    (
        "Automatic uses the graphics card when llama.cpp can, and the processor otherwise.",
        "Автоматически выбирается видеокарта, если llama.cpp умеет с ней работать, иначе процессор.",
    ),
    (
        "Automatic uses {cards} ({how}) and the processor for what does not fit on it.",
        "Автоматически используется {cards} ({how}), а что не поместилось, работает на процессоре.",
    ),
    ("Balanced", "Баланс"),
    (
        "Balanced. Writing, summaries and everyday questions.",
        "Золотая середина. Тексты, пересказы и повседневные вопросы.",
    ),
    (
        "Better answers than the small ones, and slower.",
        "Отвечает лучше маленьких, но медленнее.",
    ),
    ("Bring back the deleted chat", "Вернуть удалённый чат"),
    (
        "Bring this window up from any program",
        "Открыть это окно из любой программы",
    ),
    (
        "CUDA could not start. It needs NVIDIA driver {driver} or newer and a GeForce 16, RTX 20 or newer card. Update the driver from nvidia.com, or turn CUDA off.",
        "CUDA не запустилась. Ей нужны драйвер NVIDIA {driver} или новее и карта GeForce 16, RTX 20 или новее. Обновите драйвер с nvidia.com или выключите CUDA.",
    ),
    (
        "CUDA is often faster than Vulkan on NVIDIA cards. It needs a GeForce 16, RTX 20 or newer card, NVIDIA driver {CUDA_MIN_DRIVER} or newer, and a 661 MB download (830 MB on disk). It has not been tested on NVIDIA hardware by the maintainers; if it fails, turn it off and report the problem from Settings > About.",
        "На картах NVIDIA CUDA часто быстрее, чем Vulkan. Нужны карта GeForce 16, RTX 20 или новее, драйвер NVIDIA {CUDA_MIN_DRIVER} или новее и скачивание 661 МБ (830 МБ на диске). Авторы не проверяли её на картах NVIDIA; если не заработает, выключите и сообщите о проблеме в разделе Настройки > О программе.",
    ),
    ("Cancel", "Отмена"),
    ("Catalog cache", "Кэш каталога"),
    ("Change key", "Сменить ключ"),
    ("Change port", "Сменить порт"),
    (
        "Changes apply the next time a model loads.",
        "Изменения подействуют при следующей загрузке модели.",
    ),
    ("Chat", "Чат"),
    (
        "Chat memory {percent}% full",
        "Память чата заполнена на {percent}%",
    ),
    ("Chat options", "Действия с чатом"),
    ("Chats", "Чаты"),
    ("Chats and settings", "Чаты и настройки"),
    (
        "Chats can run on a model served by another computer or a service that speaks the OpenAI API: llama-server, LM Studio or vLLM on a stronger machine, or a hosted provider. What you type in those chats is sent to that server; chats on models in My models stay on this computer.",
        "Чат может работать на модели другого компьютера или сервиса с API как у OpenAI: llama-server, LM Studio или vLLM на машине помощнее либо платный сервис. То, что вы пишете в таких чатах, отправляется на этот сервер; чаты на моделях из раздела «Мои модели» остаются на этом компьютере.",
    ),
    (
        "Chats need llama.cpp, the program that runs models. Work offline is on, so it cannot be downloaded.",
        "Для чатов нужна llama.cpp, программа, которая запускает модели. Включена работа без интернета, поэтому скачать её нельзя.",
    ),
    (
        "Chats need llama.cpp, the program that runs models: {size} from GitHub, downloaded once.",
        "Для чатов нужна llama.cpp, программа, которая запускает модели: {size} с GitHub, скачивается один раз.",
    ),
    ("Check for updates", "Проверять обновления"),
    ("Check now", "Проверить сейчас"),
    (
        "Checking and installing Litebrisk LLM {version}…",
        "Проверяем и устанавливаем Litebrisk LLM {version}…",
    ),
    ("Checking for updates…", "Проверяем обновления…"),
    ("Checking the file…", "Проверяем файл…"),
    ("Checking whether it fits...", "Проверяем, поместится ли…"),
    ("Checking…", "Проверяем…"),
    ("Choose a model", "Выбрать модель"),
    (
        "Choose a model for this chat first.",
        "Сначала выберите модель для этого чата.",
    ),
    ("Choose several chats", "Выбрать несколько чатов"),
    ("Clear", "Удалить"),
    ("Clear filters", "Сбросить фильтры"),
    ("Clear readings", "Удалить сохранённое"),
    ("Clear selection", "Снять выделение"),
    ("Clear them below.", "Очищаются ниже."),
    ("Close", "Закрыть"),
    ("Close (Esc)", "Закрыть (Esc)"),
    (
        "Close what is open, or stop the reply",
        "Закрыть открытое или остановить ответ",
    ),
    ("Code", "Код"),
    ("Coding", "Для кода"),
    (
        "Compact model from Microsoft. Reasoning, math and long documents.",
        "Компактная модель Microsoft. Рассуждения, математика и длинные документы.",
    ),
    ("Context", "Контекст"),
    ("Context length", "Длина контекста"),
    ("Continue", "Продолжить"),
    (
        "Copies everything to another folder or drive, checks the copy, then starts again from there and deletes the old folder. Imported models outside it stay where they are.",
        "Копирует всё в другую папку или на другой диск, проверяет копию, запускается оттуда и удаляет старую папку. Добавленные модели вне папки остаются на месте.",
    ),
    ("Copy", "Копировать"),
    (
        "Copying and checking: {done} of {total}",
        "Копируем и проверяем: {done} из {total}",
    ),
    (
        "Copying the database and switching to the new folder",
        "Копируем базу данных и переключаемся на новую папку",
    ),
    (
        "Could not check for updates: {error}. Try again later.",
        "Не удалось проверить обновления: {error}. Попробуйте позже.",
    ),
    ("Create a token", "Создать токен"),
    ("Creative", "Творчески"),
    (
        "Credential Manager refused the change ({e}).",
        "Диспетчер учётных данных отклонил изменение ({e}).",
    ),
    ("Custom", "Вручную"),
    (
        "Cut off: the app closed before the reply finished",
        "Оборвано: приложение закрылось, не дописав ответ",
    ),
    ("Dark", "Тёмная"),
    ("Data folder", "Папка данных"),
    ("Delete", "Удалить"),
    ("Delete chat", "Удалить чат"),
    ("Delete model", "Удалить модель"),
    ("Delete project", "Удалить проект"),
    ("Delete prompt", "Удалить заготовку"),
    ("Delete the chosen chats", "Удалить выбранные чаты"),
    (
        "Delete the ones you do not use in My models.",
        "Ненужные удаляются в разделе «Мои модели».",
    ),
    ("Delete the {size} downloaded", "Удалить скачанное ({size})"),
    ("Delete this project?", "Удалить этот проект?"),
    (
        "Delete this project? Its {n} chats stay, outside any project.",
        "Удалить этот проект? Его {n} чат останется, вне проектов.|Удалить этот проект? Его {n} чата останутся, вне проектов.|Удалить этот проект? Его {n} чатов останутся, вне проектов.",
    ),
    (
        "Delete {n} chats",
        "Удалить {n} чат|Удалить {n} чата|Удалить {n} чатов",
    ),
    ("Delete {size}?", "Удалить {size}?"),
    ("Details", "Подробнее"),
    ("Discover", "Каталог"),
    (
        "Discover searches Hugging Face and shows whether each file fits before you download it.",
        "Каталог ищет на Hugging Face и показывает, поместится ли каждый файл, ещё до скачивания.",
    ),
    ("Dismiss", "Скрыть"),
    ("Download", "Скачать"),
    ("Download {size}", "Скачать {size}"),
    (
        "Download: {size}. Your models, chats and settings stay as they are.",
        "Размер: {size}. Модели, чаты и настройки останутся как есть.",
    ),
    ("Downloaded", "Скачано"),
    (
        "Downloading Litebrisk LLM {version}: {done} of {total}",
        "Скачиваем Litebrisk LLM {version}: {done} из {total}",
    ),
    (
        "Downloading llama.cpp, which runs models: {done} of {total}",
        "Скачиваем llama.cpp, которая запускает модели: {done} из {total}",
    ),
    (
        "Downloading the update: {percent}%",
        "Скачиваем обновление: {percent}%",
    ),
    (
        "Downloading {name}: {percent}%",
        "Скачиваем {name}: {percent}%",
    ),
    ("Downloads", "Загрузки"),
    ("Earlier runs:", "Прошлые измерения:"),
    ("Edit", "Изменить"),
    ("Edit instructions", "Изменить указания"),
    ("Edit prompt", "Изменить заготовку"),
    (
        "Editing your message. Sending replaces it and everything after it.",
        "Вы меняете своё сообщение. После отправки оно и всё, что ниже, заменится.",
    ),
    (
        "Enter saves, Shift+Enter adds a line.",
        "Enter сохраняет, Shift+Enter добавляет строку.",
    ),
    (
        "Enter saves, Shift+Enter adds a line. Applies from the next message.",
        "Enter сохраняет, Shift+Enter начинает новую строку. Действует со следующего сообщения.",
    ),
    (
        "Everything Litebrisk LLM keeps is in this folder.",
        "Всё, что хранит Litebrisk LLM, лежит в этой папке.",
    ),
    (
        "Facts and code: keeps to the likeliest answer.",
        "Факты и код: держится самого вероятного ответа.",
    ),
    ("Failed", "Не удалось"),
    ("Fast", "Быстро"),
    (
        "Fast. Short questions and quick drafts.",
        "Быстрая. Короткие вопросы и черновики.",
    ),
    ("File not found: {path}", "Файл не найден: {path}"),
    ("Find in this chat", "Найти в этом чате"),
    ("Find more models", "Найти ещё модели"),
    (
        "Find the fastest settings",
        "Подобрать самые быстрые настройки",
    ),
    ("Fits easily", "Помещается с запасом"),
    (
        "Fits with a {context}-token context, so it keeps less of the chat in mind.",
        "Помещается с контекстом {context} токенов, поэтому помнит меньшую часть чата.",
    ),
    (
        "For example: Answer briefly, in Ukrainian. You are a patient tutor.",
        "Например: Отвечай кратко, на русском. Ты терпеливый репетитор.",
    ),
    (
        "For example: Translate into Ukrainian, keep the tone:",
        "Например: Переведи на украинский, сохрани тон:",
    ),
    (
        "For example: You review contracts for a small shop. Answer in Ukrainian.",
        "Например: Ты проверяешь договоры для небольшого магазина. Отвечай на русском.",
    ),
    (
        "For hard problems: can think for minutes.",
        "Для трудных задач: может думать минутами.",
    ),
    ("For most chats.", "Для большинства чатов."),
    ("For most questions.", "Для большинства вопросов."),
    (
        "For replies that take 15 seconds or more. The notification shows nothing of the chat.",
        "Для ответов, которые занимают 15 секунд и больше. Из самого чата в уведомлении ничего не видно.",
    ),
    ("Found by search", "Найдено поиском"),
    (
        "Free software under the GNU General Public License v3.0, with the additional term in NOTICE. Inference by llama.cpp.",
        "Свободная программа под лицензией GNU General Public License v3.0 с дополнительным условием в файле NOTICE. Модели запускает llama.cpp.",
    ),
    ("Full quality", "Полное качество"),
    ("GB", "ГБ"),
    (
        "Gated models download with this account once you accept their terms on huggingface.co. The token is kept in Windows Credential Manager and sent only to huggingface.co.",
        "Модели с ограниченным доступом скачиваются с этой учётной записью, когда вы примете их условия на huggingface.co. Токен хранится в диспетчере учётных данных Windows и отправляется только на huggingface.co.",
    ),
    ("General", "Общие"),
    ("Get more models", "Скачать другие модели"),
    (
        "Go when the download finishes or you delete it.",
        "Исчезают, когда загрузка закончена или удалена.",
    ),
    ("Go with their messages.", "Удаляются вместе с сообщениями."),
    ("Graphics card", "Видеокарта"),
    ("Graphics card with helper", "Видеокарта с помощником"),
    ("Helper model", "Модель-помощник"),
    ("Hide", "Скрыть"),
    ("High", "Много"),
    ("High quality", "Высокое качество"),
    (
        "How much of the chat the model keeps in mind. Automatic takes the longest that fits the memory for models, up to {max}K tokens. Longer takes more memory; a model never gets more than it was trained for.",
        "Какую часть чата модель держит в памяти. Автоматически берётся наибольшая, которая помещается в память для моделей, до {max}K токенов. Длиннее контекст, больше памяти; модель никогда не получает больше, чем рассчитана.",
    ),
    ("How the model was compressed", "Как сжата модель"),
    ("Hugging Face account", "Учётная запись Hugging Face"),
    (
        "Hugging Face did not accept this token. Check that it was copied whole and has read access.",
        "Hugging Face не принял этот токен. Проверьте, что он скопирован целиком и даёт право чтения.",
    ),
    (
        "Hugging Face lists this repository's files only for an account that may download them.",
        "Hugging Face показывает файлы этой модели только учётным записям, которым разрешено их скачивать.",
    ),
    (
        "Hugging Face refused the download. Accept the model's terms on its page on huggingface.co while signed in, then try again.",
        "Hugging Face отказал в скачивании. Войдите на huggingface.co, примите условия на странице модели и попробуйте снова.",
    ),
    (
        "Hugging Face refused the download: this model needs an account. Add a token in Settings > Network.",
        "Hugging Face отказал в скачивании: для этой модели нужна учётная запись. Добавьте токен в разделе Настройки > Сеть.",
    ),
    (
        "Hugging Face shares this file only with an account that accepted the model's terms, so whether it fits cannot be read yet.",
        "Hugging Face отдаёт этот файл только тем, кто принял условия модели, поэтому пока нельзя узнать, поместится ли он.",
    ),
    (
        "Ideas and stories: more varied.",
        "Идеи и рассказы: разнообразнее.",
    ),
    ("Images in chats", "Изображения в чатах"),
    ("Import", "Добавить"),
    (
        "Imported, stays where it is",
        "Добавлена, лежит на своём месте",
    ),
    ("Install CUDA support", "Установить поддержку CUDA"),
    (
        "Install graphics card support",
        "Установить поддержку видеокарты",
    ),
    ("Install llama.cpp again", "Установить llama.cpp заново"),
    ("Installing the update", "Устанавливаем обновление"),
    ("Instructions", "Указания"),
    (
        "Instructions for every chat in this project",
        "Указания для всех чатов проекта",
    ),
    ("Instructions for this chat", "Указания для этого чата"),
    (
        "Its author shares it with accounts that accept their terms. Accept them on its page on huggingface.co while signed in, then download here.",
        "Автор делится ею с теми, кто принял его условия. Войдите на huggingface.co, примите их на странице модели и скачивайте здесь.",
    ),
    (
        "Its start could not be read: {error}.",
        "Не удалось прочитать начало файла: {error}.",
    ),
    ("KB", "КБ"),
    ("Keep", "Оставить"),
    ("Keeps itself small.", "Сам не даёт себе разрастись."),
    (
        "Keeps what arrived. It can be resumed or deleted after.",
        "Скачанное сохранится. Потом его можно докачать или удалить.",
    ),
    ("Key", "Ключ"),
    (
        "Key, if the server needs one",
        "Ключ, если он нужен серверу",
    ),
    (
        "Known once llama.cpp, which runs models, is installed: open a chat to install it.",
        "Станет известно, когда установится llama.cpp, которая запускает модели. Чтобы установить её, откройте чат.",
    ),
    ("Language", "Язык"),
    (
        "Largest. The best answers here, and the slowest.",
        "Самая большая. Лучшие ответы из этих моделей и самая медленная.",
    ),
    ("Last 30 days", "Последние 30 дней"),
    ("Last 7 days", "Последние 7 дней"),
    ("Later", "Позже"),
    (
        "Left out because they will not run here · {reasons}",
        "Скрыты, потому что здесь не запустятся · {reasons}",
    ),
    ("License not stated", "Лицензия не указана"),
    ("Light", "Светлая"),
    (
        "Litebrisk LLM cannot open its data folder",
        "Litebrisk LLM не может открыть папку данных",
    ),
    (
        "Litebrisk LLM cannot open its database",
        "Litebrisk LLM не может открыть базу данных",
    ),
    (
        "Litebrisk LLM connects to the internet only to download something you asked for, such as llama.cpp from github.com. It sends nothing about you or your chats.",
        "Litebrisk LLM выходит в интернет, только чтобы скачать то, что вы попросили, например llama.cpp с github.com. О вас и ваших чатах ничего не отправляется.",
    ),
    (
        "Litebrisk LLM is already running",
        "Litebrisk LLM уже запущена",
    ),
    (
        "Litebrisk LLM starts again from the new folder when the copy is checked. Until then the old folder stays in use, so cancelling or a crash loses nothing.",
        "Когда копия проверена, Litebrisk LLM запускается заново из новой папки. До этого используется старая, поэтому отмена или сбой ничего не испортят.",
    ),
    (
        "Litebrisk LLM {version} is available",
        "Вышла Litebrisk LLM {version}",
    ),
    (
        "Litebrisk LLM {version} is installed",
        "Litebrisk LLM {version} установлена",
    ),
    (
        "Litebrisk LLM {version} is installed. Restart to use it; chats and models stay as they are.",
        "Litebrisk LLM {version} установлена. Перезапустите, чтобы начать ею пользоваться; чаты и модели останутся как есть.",
    ),
    ("Loading it on the graphics card", "Загружаем на видеокарту"),
    (
        "Loading it on the graphics card with its helper",
        "Загружаем на видеокарту вместе с помощником",
    ),
    ("Loading it on the processor", "Загружаем на процессор"),
    (
        "Loading it on the processor with its helper",
        "Загружаем на процессор вместе с помощником",
    ),
    ("Loading the model…", "Загружаем модель…"),
    (
        "Loading the model… {percent}%",
        "Загружаем модель… {percent}%",
    ),
    ("Loading {name}…", "Загружаем {name}…"),
    ("Loading {name}… {percent}%", "Загружаем {name}… {percent}%"),
    (
        "Loads the model alone and with its helper, and times three short replies each way. Takes a few minutes.",
        "Загружает модель отдельно и вместе с помощником и в каждом случае засекает время трёх коротких ответов. Займёт несколько минут.",
    ),
    (
        "Loads the model and times three short replies. Takes a minute or two.",
        "Загружает модель и засекает время трёх коротких ответов. Займёт минуту или две.",
    ),
    (
        "Loads the model on the graphics card and on the processor, and times three short replies each way. Takes a few minutes.",
        "Загружает модель на видеокарту и на процессор и в каждом случае засекает время трёх коротких ответов. Займёт несколько минут.",
    ),
    (
        "Loads the model on the graphics card, on the processor, and with its helper, and times three short replies each way. Takes a few minutes.",
        "Загружает модель на видеокарту, на процессор и вместе с помощником и в каждом случае засекает время трёх коротких ответов. Займёт несколько минут.",
    ),
    ("Local API", "Локальный API"),
    (
        "Looking for models that run on this computer…",
        "Ищу модели, которые пойдут на этом компьютере…",
    ),
    ("Low", "Мало"),
    ("MB", "МБ"),
    (
        "Measured {when} at a context of {context} tokens.",
        "Измерено {when} при контексте {context} токенов.",
    ),
    (
        "Measured {when} with {helper} at a context of {context} tokens.",
        "Измерено {when} на {helper} при контексте {context} токенов.",
    ),
    ("Measuring the speed of {name}", "Измеряем скорость {name}"),
    ("Measuring…", "Считаем…"),
    ("Medium", "Средне"),
    ("Memory", "Память"),
    ("Memory for models", "Память для моделей"),
    (
        "Menus and pages fade in and the text cursor moves smoothly. Off when animation effects are off in Windows.",
        "Меню и страницы появляются плавно, курсор в тексте движется мягко. Если эффекты анимации выключены в Windows, их нет и здесь.",
    ),
    ("Model", "Модель"),
    ("Model for new chats", "Модель для новых чатов"),
    ("Models", "Модели"),
    (
        "Models from Hugging Face that run on this computer. Searching sends your words to huggingface.co.",
        "Модели с Hugging Face, которые пойдут на этом компьютере. Слова поиска отправляются на huggingface.co.",
    ),
    (
        "Models may use {limit} of this computer's {total} of memory; {free} is free now. Change it in Settings > Models.",
        "Моделям доступно {limit} из {total} памяти этого компьютера; сейчас свободно {free}. Изменить можно в разделе Настройки > Модели.",
    ),
    (
        "Models may use {limit} of this computer's {total}, which leaves {left} for Windows and other programs.",
        "Моделям доступно {limit} из {total} этого компьютера; {left} остаётся Windows и другим программам.",
    ),
    (
        "Models run on the processor only. Slower, and the graphics card stays free for other programs.",
        "Модели работают только на процессоре. Это медленнее, зато видеокарта свободна для других программ.",
    ),
    (
        "Models run on this computer, offline. Nothing you type leaves it. You can add or remove models later.",
        "Модели работают на этом компьютере, без интернета. Всё, что вы пишете, остаётся здесь. Модели можно добавить или удалить позже.",
    ),
    (
        "Models that read images run without a helper.",
        "Модели, которые читают изображения, работают без помощника.",
    ),
    (
        "Models you download or add appear here.",
        "Здесь появятся модели, которые вы скачаете или добавите.",
    ),
    (
        "More than the {limit} for models. Raise it in Settings > Models.",
        "Больше, чем {limit} для моделей. Увеличить можно в разделе Настройки > Модели.",
    ),
    (
        "More than the {total} this computer has.",
        "Больше, чем {total} этого компьютера.",
    ),
    ("Most downloaded", "По скачиваниям"),
    ("Most liked", "По лайкам"),
    ("Move", "Перенести"),
    ("Move here", "Перенести сюда"),
    ("Move to a new project", "Перенести в новый проект"),
    ("Move to another folder", "Перенести в другую папку"),
    ("Move to {name}", "Перенести в {name}"),
    (
        "Move {size} to {folder}? A loaded model stops while the folder is copied.",
        "Перенести {size} в {folder}? На время копирования загруженная модель остановится.",
    ),
    ("Moving the data folder", "Переносим папку данных"),
    ("My models", "Мои модели"),
    (
        "My models is measuring a model's speed. Send again when it is done, or stop it there.",
        "В разделе «Мои модели» измеряется скорость модели. Отправьте снова, когда закончится, или остановите измерение там.",
    ),
    ("My server", "Мой сервер"),
    ("Name", "Название"),
    ("Needs account", "Нужна учётная запись"),
    ("Needs an account", "Нужна учётная запись"),
    ("Network", "Сеть"),
    ("Network settings", "Настройки сети"),
    ("New chat", "Новый чат"),
    ("New key", "Новый ключ"),
    (
        "New key; leave empty for none",
        "Новый ключ; оставьте пустым, если не нужен",
    ),
    ("New project", "Новый проект"),
    ("New prompt", "Новая заготовка"),
    ("Newest", "Сначала новые"),
    ("Next control", "К следующему элементу"),
    ("Next match", "Следующее совпадение"),
    ("Next match (Enter)", "Следующее совпадение (Enter)"),
    ("Next version", "Следующий вариант"),
    (
        "No chat contains “{query}”.",
        "Ни в одном чате нет «{query}».",
    ),
    ("No command matches.", "Такой команды нет."),
    (
        "No connections at all. Models and llama.cpp already on this computer keep working.",
        "Никаких соединений. Модели и llama.cpp, которые уже есть на компьютере, продолжат работать.",
    ),
    ("No files to download", "Нет файлов для скачивания"),
    (
        "No graphics card was found, so models run on the processor.",
        "Видеокарта не найдена, поэтому модели работают на процессоре.",
    ),
    (
        "No helper: it takes a much smaller model of the same family, and none of yours is one.",
        "Помощника нет: им может быть гораздо меньшая модель того же семейства, а среди ваших такой нет.",
    ),
    (
        "No starred replies. Click the star under a reply to keep it here.",
        "Избранных ответов нет. Нажмите звёздочку под ответом, и он останется здесь.",
    ),
    (
        "No starred reply contains “{query}”.",
        "Ни в одном избранном ответе нет «{query}».",
    ),
    ("None saved", "Пока ничего"),
    (
        "None yet. New chat starts one here, and Move to in a chat's menu brings one in.",
        "Пока нет. Кнопка «Новый чат» начнёт чат здесь, а «Перенести» в меню чата добавит уже начатый.",
    ),
    ("Not a chat model", "Не для чата"),
    (
        "Not enough free space: the queue needs {needed} more and the drive has {free} free.",
        "Не хватает места: всей очереди нужно ещё {needed}, а на диске свободно {free}.",
    ),
    ("Not found", "Не найдено"),
    ("Not supported by llama.cpp", "Не поддерживается llama.cpp"),
    (
        "Nothing found here runs on this computer. Try other words or a smaller size.",
        "Из найденного на этом компьютере ничего не запустится. Попробуйте другие слова или меньший размер.",
    ),
    (
        "Nothing on Hugging Face matches. Try other words or fewer filters.",
        "На Hugging Face ничего не нашлось. Попробуйте другие слова или меньше фильтров.",
    ),
    (
        "Nothing was changed. Download the release from GitHub and check it against SHA256SUMS.",
        "Ничего не изменилось. Скачайте выпуск с GitHub и сверьте его с SHA256SUMS.",
    ),
    (
        "Nothing was changed. Fix the problem above, for example by connecting the drive that holds the folder, and start Litebrisk LLM again.",
        "Ничего не изменилось. Устраните проблему, например подключите диск с этой папкой, и запустите Litebrisk LLM снова.",
    ),
    (
        "Nothing was changed. The database is app.sqlite3 in the data folder.",
        "Ничего не изменилось. База данных хранится в файле app.sqlite3 в папке данных.",
    ),
    (
        "Notify me when a long reply is done",
        "Уведомлять, когда долгий ответ готов",
    ),
    ("Off", "Выкл."),
    (
        "Off: this model writes alone.",
        "Выключен: эта модель пишет одна.",
    ),
    ("Older", "Раньше"),
    ("On Hugging Face", "На Hugging Face"),
    (
        "Once a day at most, when Litebrisk LLM starts, it asks github.com for the latest version. Nothing is downloaded or installed until you click Update.",
        "Не чаще раза в день, при запуске, Litebrisk LLM узнаёт у github.com последнюю версию. Ничего не скачивается и не устанавливается, пока вы не нажмёте «Обновить».",
    ),
    (
        "Only programs on this computer can connect, and only with the key; web pages cannot. New key stops the old one from working.",
        "Подключиться могут только программы на этом компьютере и только с ключом; веб-страницы не могут. После кнопки «Новый ключ» старый перестаёт работать.",
    ),
    (
        "Only the last {limit} are listed. Type words to find the others.",
        "Показаны только последние {limit}. Чтобы найти остальные, введите слова из них.",
    ),
    (
        "Only this model. Changes apply the next time it loads; the memory bar above shows the new estimate.",
        "Только для этой модели. Изменения подействуют при следующей загрузке; полоса памяти выше показывает новую оценку.",
    ),
    (
        "Only {free} free now: close other programs before you load it.",
        "Сейчас свободно только {free}: закройте другие программы, прежде чем загружать её.",
    ),
    ("Open My models", "Открыть «Мои модели»"),
    ("Open in File Explorer", "Открыть в Проводнике"),
    ("Open on GitHub", "Открыть на GitHub"),
    ("Open on Hugging Face", "Открыть на Hugging Face"),
    ("Open the project page", "Открыть страницу проекта"),
    ("Open the release page", "Открыть страницу выпуска"),
    ("Open {section} settings", "Открыть настройки: {section}"),
    (
        "OpenAI's open model. Large, but only a small part of it works per word, so it is fast.",
        "Открытая модель OpenAI. Большая, но на каждое слово работает лишь малая её часть, поэтому быстрая.",
    ),
    (
        "Opens an issue on GitHub with a description of this computer that you see first. It holds no file paths, no user name and nothing from your chats.",
        "Открывает обращение на GitHub с описанием этого компьютера, которое вы сначала увидите. В нём нет путей к файлам, имени пользователя и ничего из ваших чатов.",
    ),
    ("Other keys", "Другие клавиши"),
    (
        "Other programs on this computer, such as editors, scripts and chat apps, can use your models through an OpenAI-compatible API. What they send and receive is not saved in your chats.",
        "Другие программы на этом компьютере, например редакторы, скрипты и чаты, могут пользоваться вашими моделями через API как у OpenAI. То, что они отправляют и получают, не сохраняется в ваших чатах.",
    ),
    ("Over 20B", "Больше 20B"),
    ("Overhead", "Служебное"),
    ("Own", "собственная"),
    ("Own settings: {settings}", "Свои настройки: {settings}"),
    (
        "Part of it runs on the processor, which is slower.",
        "Часть работает на процессоре, а он медленнее.",
    ),
    ("Paste text or a picture", "Вставить текст или картинку"),
    ("Pause", "Пауза"),
    ("Pause all", "Приостановить все"),
    ("Paused, {amount}", "Пауза, {amount}"),
    ("Pick a model to start", "Выберите первую модель"),
    ("Picked for this computer", "Подобрано для этого компьютера"),
    ("Pin", "Закрепить"),
    ("Pin chat", "Закрепить чат"),
    ("Port", "Порт"),
    ("Port 11434", "Порт 11434"),
    (
        "Port 11434 could not be opened: {reason}.",
        "Не удалось открыть порт 11434: {reason}.",
    ),
    (
        "Port {port} cannot be used: {reason}. Another local model server may be running; stop it, then turn this on again.",
        "Порт {port} использовать нельзя: {reason}. Возможно, запущен другой локальный сервер моделей; остановите его и включите снова.",
    ),
    (
        "Port {port} cannot be used: {reason}. Pick another port below.",
        "Порт {port} использовать нельзя: {reason}. Выберите другой порт ниже.",
    ),
    (
        "Portable: the folder sits next to the program.",
        "Переносная копия: папка лежит рядом с программой.",
    ),
    ("Precise", "Точно"),
    ("Previous control", "К предыдущему элементу"),
    ("Previous match", "Предыдущее совпадение"),
    (
        "Previous match (Shift+Enter)",
        "Предыдущее совпадение (Shift+Enter)",
    ),
    ("Previous version", "Предыдущий вариант"),
    ("Processor only", "Только процессор"),
    (
        "Processor only with helper",
        "Только процессор с помощником",
    ),
    ("Project name", "Название проекта"),
    (
        "Reading the conversation… {percent}%",
        "Модель читает переписку… {percent}%",
    ),
    ("Reading the list of files…", "Читаем список файлов…"),
    (
        "Reading the start of the file to see whether it fits…",
        "Читаем начало файла, чтобы узнать, поместится ли он…",
    ),
    (
        "Reading what Windows says about this computer…",
        "Узнаём у Windows об этом компьютере…",
    ),
    ("Reading your message…", "Модель читает сообщение…"),
    (
        "Reading {n} files",
        "Читаем {n} файл|Читаем {n} файла|Читаем {n} файлов",
    ),
    (
        "Reading {n} files…",
        "Читаем {n} файл…|Читаем {n} файла…|Читаем {n} файлов…",
    ),
    ("Reads images", "Читает изображения"),
    ("Reads images, +{size}", "Читает изображения, +{size}"),
    ("Reasoning", "Рассуждает"),
    (
        "Recommended for this computer",
        "Советуем для этого компьютера",
    ),
    ("Redo typing", "Повторить ввод"),
    ("Refresh models", "Обновить список моделей"),
    ("Refreshing…", "Обновляем…"),
    ("Regenerate", "Ответить заново"),
    (
        "Remote models are sent text only. Remove the images, or choose a model in My models marked Reads images.",
        "Моделям на серверах отправляется только текст. Уберите изображения или выберите в разделе «Мои модели» модель с пометкой «Читает изображения».",
    ),
    ("Remote servers", "Другие серверы"),
    ("Remove", "Убрать"),
    ("Remove document", "Убрать документ"),
    (
        "Remove from list (the file stays)",
        "Убрать из списка (файл останется)",
    ),
    ("Remove from projects", "Убрать из проектов"),
    ("Remove from {name}", "Убрать из {name}"),
    ("Remove image", "Убрать изображение"),
    ("Remove server", "Убрать сервер"),
    ("Remove the star", "Убрать из избранного"),
    ("Remove token", "Удалить токен"),
    (
        "Removing a server removes its key and models. Its chats stay, with no model until you pick one.",
        "Вместе с сервером удаляются его ключ и модели. Чаты останутся, но без модели, пока вы не выберете другую.",
    ),
    ("Rename", "Переименовать"),
    ("Rename chat", "Переименовать чат"),
    ("Rename project", "Переименовать проект"),
    ("Report", "Сообщить"),
    ("Report a problem", "Сообщить о проблеме"),
    ("Restart now", "Перезапустить"),
    ("Resume", "Продолжить"),
    ("Resume all", "Продолжить все"),
    ("Resume download", "Продолжить скачивание"),
    ("Resume download ({size})", "Продолжить скачивание ({size})"),
    ("Roleplay", "Ролевые игры"),
    ("Rough", "Черновое"),
    ("Run again", "Измерить снова"),
    ("Run models on", "Где запускать модели"),
    ("Run on", "Где запускать"),
    (
        "Runs on {server}. Messages in this chat are sent to {host}.",
        "Работает на {server}. Сообщения этого чата отправляются на {host}.",
    ),
    ("Runs the models.", "На ней работают модели."),
    ("Same as app ({value})", "Как в приложении ({value})"),
    ("Save", "Сохранить"),
    ("Save as Markdown…", "Сохранить как Markdown…"),
    ("Save as Word…", "Сохранить как Word…"),
    ("Save instructions", "Сохранить указания"),
    ("Save key", "Сохранить ключ"),
    ("Save token", "Сохранить токен"),
    ("Saved readings", "Прочитанные длинные чаты"),
    ("Saved readings of long chats", "Прочитанные длинные чаты"),
    (
        "Search Hugging Face, for example qwen, llama or mistral",
        "Поиск на Hugging Face, например qwen, llama или mistral",
    ),
    ("Search chats", "Поиск в чатах"),
    ("Search commands", "Поиск команд"),
    ("Search failed: {error}.", "Поиск не удался: {error}."),
    ("Searching Hugging Face…", "Ищем на Hugging Face…"),
    ("Searching…", "Ищем…"),
    ("Send (Enter)", "Отправить (Enter)"),
    ("Send the message", "Отправить сообщение"),
    (
        "Sent before each chat's own instructions. Use them for what the chats share: a role, a language, background the model should know.",
        "Отправляются перед указаниями самого чата. Подходят для общего: роль, язык, что модели нужно знать.",
    ),
    ("Server", "Сервер"),
    ("Set by hand", "Настроить вручную"),
    (
        "Set by the LITEBRISK_LLM_DATA environment variable.",
        "Задана переменной среды LITEBRISK_LLM_DATA.",
    ),
    ("Settings", "Настройки"),
    (
        "Settings could not be saved ({reason}). The change applies until Litebrisk LLM is closed.",
        "Не удалось сохранить настройки ({reason}). Изменение действует, пока Litebrisk LLM не закрыта.",
    ),
    ("Settings for this model", "Настройки этой модели"),
    ("Shared memory", "Общая память"),
    (
        "Shortcut that brings this window up",
        "Сочетание клавиш, которое открывает это окно",
    ),
    (
        "Shorten it, attach less, or choose a model with a longer context.",
        "Сократите его, приложите меньше или выберите модель с более длинным контекстом.",
    ),
    ("Show", "Показать"),
    ("Show all chats", "Показать все чаты"),
    ("Show in folder", "Показать в папке"),
    ("Show more", "Показать ещё"),
    ("Show starred replies", "Показать избранные ответы"),
    ("Show {hidden} more", "Показать ещё {hidden}"),
    (
        "Show {n} more versions",
        "Показать ещё {n} версию|Показать ещё {n} версии|Показать ещё {n} версий",
    ),
    (
        "Signed in to Hugging Face as {name}.",
        "Вы вошли в Hugging Face как {name}.",
    ),
    ("Skip this version", "Пропустить эту версию"),
    ("Slower than reading", "Медленнее чтения"),
    (
        "Smallest and quickest. Simple questions and short replies.",
        "Самая маленькая и быстрая. Простые вопросы и короткие ответы.",
    ),
    (
        "Some editor extensions and chat apps only know the /api/chat and /api/generate style on 127.0.0.1:11434 and send no key. The app can answer them too.",
        "Некоторые расширения редакторов и чаты знают только запросы вида /api/chat и /api/generate на 127.0.0.1:11434 и не отправляют ключ. Приложение может отвечать и им.",
    ),
    (
        "Some models, such as Llama and Gemma, download only for a Hugging Face account whose owner accepted their terms. To use them, create a token with read access on huggingface.co and paste it here. It is kept in Windows Credential Manager and sent only to huggingface.co.",
        "Некоторые модели, например Llama и Gemma, скачиваются только с учётной записью Hugging Face, владелец которой принял их условия. Чтобы ими пользоваться, создайте на huggingface.co токен с правом чтения и вставьте его сюда. Он хранится в диспетчере учётных данных Windows и отправляется только на huggingface.co.",
    ),
    ("Something else", "Другое"),
    ("Speed", "Скорость"),
    ("Star this reply", "В избранное"),
    ("Starred reply", "Избранный ответ"),
    ("Start a chat", "Начать чат"),
    ("Start a new line", "Новая строка"),
    ("Stop", "Остановить"),
    ("Stop (Esc)", "Остановить (Esc)"),
    ("Stop reading", "Остановить чтение"),
    ("Stop the reply", "Остановить ответ"),
    (
        "Stop the reply or wait for it to change the model",
        "Чтобы сменить модель, остановите ответ или дождитесь его конца",
    ),
    ("Stopped", "Остановлено"),
    (
        "Stopping the loaded model",
        "Останавливаем загруженную модель",
    ),
    ("Storage", "Хранилище"),
    (
        "Strong all-rounder. Slow without a graphics card.",
        "Сильная и разносторонняя. Без видеокарты медленная.",
    ),
    ("Style", "Стиль"),
    ("Suggested", "Советуем"),
    (
        "Switch to that window, or close it and start Litebrisk LLM again.",
        "Перейдите в то окно или закройте его и запустите Litebrisk LLM снова.",
    ),
    ("System", "Как в Windows"),
    (
        "System follows the Windows setting and changes with it.",
        "«Как в Windows» следует настройке Windows и меняется вместе с ней.",
    ),
    ("TB", "ТБ"),
    ("Take out of the queue", "Убрать из очереди"),
    (
        "Take out of the queue and delete what arrived",
        "Убрать из очереди и удалить скачанное",
    ),
    ("Takes most of the memory", "Займёт почти всю память"),
    (
        "Text you send often. Type / in the empty message box to put it there; the list shows its first line.",
        "Текст, который вы часто отправляете. Введите / в пустом поле сообщения, чтобы его вставить; в списке видна первая строка.",
    ),
    ("That does not look like a key.", "Это не похоже на ключ."),
    (
        "That is not a Hugging Face token. Copy it again from huggingface.co.",
        "Это не токен Hugging Face. Скопируйте его ещё раз с huggingface.co.",
    ),
    (
        "The Hugging Face token could not be read from Credential Manager ({error}), so gated models cannot be downloaded.",
        "Не удалось прочитать токен Hugging Face из диспетчера учётных данных ({error}), поэтому модели с ограниченным доступом скачать нельзя.",
    ),
    (
        "The attached files are still being read.",
        "Приложенные файлы ещё читаются.",
    ),
    (
        "The change was not saved: {e}.",
        "Изменение не сохранено: {e}.",
    ),
    (
        "The chat could not be deleted: {error}.",
        "Не удалось удалить чат: {error}.",
    ),
    (
        "The chat could not be moved: {error}.",
        "Не удалось перенести чат: {error}.",
    ),
    ("The chat could not be read", "Не удалось прочитать чат"),
    (
        "The chat could not be read: {error}.",
        "Не удалось прочитать чат: {error}.",
    ),
    ("The chat could not be saved", "Не удалось сохранить чат"),
    (
        "The chat could not be saved: {e}.",
        "Не удалось сохранить чат: {e}.",
    ),
    (
        "The chat list could not be read: {error}.",
        "Не удалось прочитать список чатов: {error}.",
    ),
    (
        "The chat no longer fits the model's context. Above this line it sees only your messages, shortened.",
        "Чат не помещается в контекст модели. Выше этой черты она видит только ваши сообщения, сокращённые.",
    ),
    (
        "The chat no longer fits the model's context. Start a new chat, or choose a longer context in Settings > Models.",
        "Чат больше не помещается в контекст модели. Начните новый чат или выберите контекст длиннее в разделе Настройки > Модели.",
    ),
    (
        "The chats could not be deleted: {error}.",
        "Не удалось удалить чаты: {error}.",
    ),
    (
        "The data folder is now {here}. The app did not write {files}, so they stayed in {old}.",
        "Папка данных теперь {here}. В старой папке {old} осталось то, что записало не приложение: {files}.",
    ),
    (
        "The data folder is now {here}. The old folder was deleted.",
        "Папка данных теперь {here}. Старая папка удалена.",
    ),
    ("The file", "Файл"),
    (
        "The file changed since it was added: {path}",
        "Файл изменился с тех пор, как его добавили: {path}",
    ),
    (
        "The file dialog could not open: {error}.",
        "Не удалось открыть окно выбора файла: {error}.",
    ),
    (
        "The file of {model} was moved, deleted or replaced, so it cannot answer.",
        "Файл модели {model} перемещён, удалён или заменён, поэтому она не может отвечать.",
    ),
    (
        "The folder was copied, but Litebrisk LLM could not start again ({e}). Close it and start it again to finish the move.",
        "Папка скопирована, но Litebrisk LLM не смогла запуститься заново ({e}). Закройте её и запустите снова, чтобы закончить перенос.",
    ),
    (
        "The folder was not moved: {error}.",
        "Папка не перенесена: {error}.",
    ),
    (
        "The instructions could not be saved: {error}.",
        "Не удалось сохранить указания: {error}.",
    ),
    (
        "The key could not be saved in Credential Manager ({error}), so the server was not added.",
        "Не удалось сохранить ключ в диспетчере учётных данных ({error}), поэтому сервер не добавлен.",
    ),
    (
        "The knowledge of a 30B model at nearly the speed of a 3B one. Needs the memory of the 30B.",
        "Знания модели 30B почти со скоростью модели 3B. Памяти нужно как для 30B.",
    ),
    (
        "The larger ones answer better, the smaller ones faster.",
        "Большие отвечают лучше, маленькие быстрее.",
    ),
    (
        "The local API could not start: {reason}.",
        "Не удалось запустить локальный API: {reason}.",
    ),
    (
        "The local API is answering with this model. Try again when it is done.",
        "Локальный API отвечает этой моделью. Попробуйте ещё раз, когда он закончит.",
    ),
    (
        "The local API is answering with {name}. Send again when it is done, or switch this chat to {name}.",
        "Локальный API отвечает моделью {name}. Отправьте снова, когда закончит, или переключите этот чат на {name}.",
    ),
    (
        "The message could not be saved",
        "Не удалось сохранить сообщение",
    ),
    ("The model", "Модель"),
    (
        "The model choice was not saved: {error}.",
        "Выбор модели не сохранён: {error}.",
    ),
    (
        "The model could not be added: {error}.",
        "Не удалось добавить модель: {error}.",
    ),
    (
        "The model could not be deleted: {error}.",
        "Не удалось удалить модель: {error}.",
    ),
    (
        "The model could not be removed: {error}.",
        "Не удалось убрать модель: {error}.",
    ),
    (
        "The model could not be saved: {error}.",
        "Не удалось сохранить модель: {error}.",
    ),
    (
        "The model kept writing the same text, so the reply was stopped. Regenerate it, or try a larger model.",
        "Модель повторяла один и тот же текст, поэтому ответ остановлен. Попросите ответить заново или возьмите модель побольше.",
    ),
    (
        "The model list could not be read: {error}.",
        "Не удалось прочитать список моделей: {error}.",
    ),
    (
        "The model list was not saved: {e}.",
        "Список моделей не сохранён: {e}.",
    ),
    (
        "The model no longer sees the messages above: they do not fit its context.",
        "Модель больше не видит сообщения выше: они не помещаются в её контекст.",
    ),
    (
        "The model reads these before every message: a role, a language, how long to answer. They take part of the context. Leave empty for none.",
        "Модель читает их перед каждым сообщением: роль, язык, длина ответа. Они занимают часть контекста. Если не нужны, оставьте поле пустым.",
    ),
    (
        "The model was downloaded but could not be added to the list: {error}.",
        "Модель скачана, но не добавилась в список: {error}.",
    ),
    (
        "The model was taken off the list, but its file could not be deleted ({e}). Delete it in File Explorer: {path}",
        "Модель убрана из списка, но её файл не удалось удалить ({e}). Удалите его в Проводнике: {path}",
    ),
    (
        "The model's context of {context} tokens has no room for the rest of this reply. Choose a longer context in Settings > Models.",
        "В контексте модели, {context} токенов, нет места для продолжения этого ответа. Выберите контекст длиннее в разделе Настройки > Модели.",
    ),
    (
        "The model's settings could not be saved: {error}.",
        "Не удалось сохранить настройки модели: {error}.",
    ),
    (
        "The name could not be saved: {error}.",
        "Не удалось сохранить название: {error}.",
    ),
    (
        "The new version is installed but could not be started ({e}). Close Litebrisk LLM and start it again.",
        "Новая версия установлена, но не запустилась ({e}). Закройте Litebrisk LLM и запустите её снова.",
    ),
    (
        "The old llama.cpp could not be deleted: {error}.",
        "Не удалось удалить старую llama.cpp: {error}.",
    ),
    (
        "The one the last chat used",
        "Та, что была в последнем чате",
    ),
    (
        "The other answer could not be shown: {error}.",
        "Не удалось показать другой ответ: {error}.",
    ),
    (
        "The partial download could not be deleted: {error}.",
        "Не удалось удалить недокачанный файл: {error}.",
    ),
    ("The pasted image", "Вставленное изображение"),
    (
        "The port must be a number from {LOWEST_PORT} to 65535.",
        "Порт должен быть числом от {LOWEST_PORT} до 65535.",
    ),
    (
        "The project could not be created: {error}.",
        "Не удалось создать проект: {error}.",
    ),
    (
        "The project could not be deleted: {error}.",
        "Не удалось удалить проект: {error}.",
    ),
    (
        "The project could not be renamed: {error}.",
        "Не удалось переименовать проект: {error}.",
    ),
    (
        "The projects could not be read: {error}.",
        "Не удалось прочитать проекты: {error}.",
    ),
    (
        "The prompt was not saved: it is longer than {limit}.",
        "Заготовка не сохранена: она длиннее {limit}.",
    ),
    (
        "The prompt was not saved: {error}.",
        "Заготовка не сохранена: {error}.",
    ),
    (
        "The remote servers could not be read: {error}.",
        "Не удалось прочитать список других серверов: {error}.",
    ),
    ("The reply could not be saved", "Не удалось сохранить ответ"),
    (
        "The reply could not be saved: {error}.",
        "Не удалось сохранить ответ: {error}.",
    ),
    ("The reply is ready.", "Ответ готов."),
    (
        "The reply stopped at the model's context limit of {context} tokens. Continue makes room by leaving out the oldest messages. A longer context is in Settings > Models.",
        "Ответ дошёл до предела контекста модели, {context} токенов. Кнопка «Продолжить» освободит место: самые старые сообщения модель больше не увидит. Контекст длиннее выбирается в разделе Настройки > Модели.",
    ),
    (
        "The reply stopped at the model's context limit of {context} tokens. Start a new chat, or choose a longer context in Settings > Models.",
        "Ответ дошёл до предела контекста модели, {context} токенов. Начните новый чат или выберите контекст длиннее в разделе Настройки > Модели.",
    ),
    (
        "The reply stopped before its end.",
        "Ответ прервался, не дойдя до конца.",
    ),
    (
        "The saved Hugging Face token is not one; add it again.",
        "Сохранённый токен Hugging Face не похож на токен; добавьте его снова.",
    ),
    (
        "The saved prompts could not be read: {error}.",
        "Не удалось прочитать заготовки: {error}.",
    ),
    (
        "The server could not be removed: {error}.",
        "Не удалось убрать сервер: {error}.",
    ),
    (
        "The server has no model list at this address. OpenAI-compatible addresses usually end in /v1.",
        "По этому адресу у сервера нет списка моделей. Адреса API как у OpenAI обычно заканчиваются на /v1.",
    ),
    (
        "The server lists no models now; the list was kept.",
        "Сейчас сервер не показывает ни одной модели; прежний список сохранён.",
    ),
    (
        "The server lists no models.",
        "Сервер не показывает ни одной модели.",
    ),
    (
        "The server refused the key. Check that it was copied whole.",
        "Сервер не принял ключ. Проверьте, что он скопирован целиком.",
    ),
    (
        "The server refused the key. Enter a working one in Settings > Remote servers.",
        "Сервер не принял ключ. Введите рабочий в разделе Настройки > Другие серверы.",
    ),
    (
        "The server stopped the reply at its length limit. Start a new chat, or ask for a shorter answer.",
        "Сервер остановил ответ на своём пределе длины. Начните новый чат или попросите ответить короче.",
    ),
    ("The server was not saved: {e}.", "Сервер не сохранён: {e}."),
    (
        "The server was removed, but Credential Manager did not delete its key ({error}). Remove \"{name}\" there.",
        "Сервер убран, но диспетчер учётных данных не удалил его ключ ({error}). Удалите там «{name}».",
    ),
    (
        "The server's key could not be read from Credential Manager ({error}).",
        "Не удалось прочитать ключ сервера из диспетчера учётных данных ({error}).",
    ),
    (
        "The server's key in Credential Manager is not text. Enter it again in Settings > Remote servers.",
        "Ключ сервера в диспетчере учётных данных не является текстом. Введите его снова в разделе Настройки > Другие серверы.",
    ),
    (
        "The server's key is missing from Credential Manager. Enter it again in Settings > Remote servers.",
        "В диспетчере учётных данных нет ключа сервера. Введите его снова в разделе Настройки > Другие серверы.",
    ),
    (
        "The server's models could not be listed: {error}.",
        "Не удалось получить список моделей сервера: {error}.",
    ),
    (
        "The star could not be saved: {error}.",
        "Не удалось сохранить отметку: {error}.",
    ),
    (
        "The title could not be saved: {error}.",
        "Не удалось сохранить название: {error}.",
    ),
    (
        "The token could not be checked: {error}.",
        "Не удалось проверить токен: {error}.",
    ),
    (
        "The token could not be saved in Credential Manager ({error}).",
        "Не удалось сохранить токен в диспетчере учётных данных ({error}).",
    ),
    (
        "The token is no longer used, but Credential Manager did not delete it ({error}). It is listed there as “{TOKEN_TARGET}”.",
        "Токен больше не используется, но диспетчер учётных данных не удалил его ({error}). Там он называется «{TOKEN_TARGET}».",
    ),
    (
        "The update could not be verified ({error}), so it was not installed.",
        "Не удалось проверить подлинность обновления ({error}), поэтому оно не установлено.",
    ),
    (
        "The update failed: {error}. Nothing was changed; try again later.",
        "Обновление не удалось: {error}. Ничего не изменилось; попробуйте позже.",
    ),
    ("Theme", "Тема"),
    (
        "There are no models on this computer. Download one to go on with this chat.",
        "На этом компьютере нет моделей. Скачайте любую, чтобы продолжить этот чат.",
    ),
    ("Thinking", "Размышления"),
    (
        "Thinking… {n} words",
        "Думает… {n} слово|Думает… {n} слова|Думает… {n} слов",
    ),
    (
        "This computer has a graphics card, but the installed runtime is for the processor only.",
        "На этом компьютере есть видеокарта, но установленная llama.cpp рассчитана только на процессор.",
    ),
    (
        "This computer's memory could not be read.",
        "Не удалось узнать, сколько памяти у этого компьютера.",
    ),
    (
        "This copy was not installed by the setup, so it cannot update itself. Download the new version from the release page.",
        "Эта копия поставлена без программы установки, поэтому не может обновить себя сама. Скачайте новую версию со страницы выпуска.",
    ),
    (
        "This folder is set by the LITEBRISK_LLM_DATA variable or by a portable copy, so it moves with them, not from here.",
        "Эта папка задана переменной LITEBRISK_LLM_DATA или переносной копией, поэтому переносится вместе с ними, а не отсюда.",
    ),
    (
        "This is Litebrisk LLM {version}.",
        "Это Litebrisk LLM {version}.",
    ),
    (
        "This is everything the report includes. Open on GitHub shows it in an issue you can edit; nothing is sent until you submit it there, which needs a GitHub account.",
        "Это всё, что войдёт в обращение. «Открыть на GitHub» покажет его в форме, которую можно изменить; ничего не отправится, пока вы не отправите его там, а для этого нужна учётная запись GitHub.",
    ),
    ("This list", "Этот список"),
    (
        "This message takes {tokens} tokens, and the model's context of {context} has room for {room} beside the reply.",
        "Сообщение занимает {tokens} токенов, а в контексте модели на {context} есть место для {room}, не считая ответа.",
    ),
    (
        "This model needs a Hugging Face account and its author's approval. Add a token in Settings > Network to download it.",
        "Для этой модели нужны учётная запись Hugging Face и согласие автора. Чтобы скачать её, добавьте токен в разделе Настройки > Сеть.",
    ),
    (
        "This reply is in another version of the chat, which cannot be shown while a reply is being written or a message is edited.",
        "Этот ответ в другой версии чата. Её нельзя показать, пока пишется ответ или правится сообщение.",
    ),
    (
        "This repository has no GGUF models the app can download.",
        "В этом репозитории нет моделей GGUF, которые программа может скачать.",
    ),
    (
        "This version of llama.cpp cannot run {kind} models yet. A later version of Litebrisk LLM may.",
        "Эта версия llama.cpp пока не умеет запускать модели {kind}. Возможно, сможет одна из следующих версий Litebrisk LLM.",
    ),
    (
        "Thought for {n} words",
        "Размышление: {n} слово|Размышление: {n} слова|Размышление: {n} слов",
    ),
    ("To the end", "В конец"),
    ("To {folder}", "В {folder}"),
    ("Today", "Сегодня"),
    (
        "Too large even with part of it on the processor.",
        "Слишком большая, даже если часть работает на процессоре.",
    ),
    (
        "Too large for this computer",
        "Слишком большая для этого компьютера",
    ),
    ("Total", "Всего"),
    ("Trending", "Сейчас популярны"),
    ("Try again", "Попробовать снова"),
    ("Turn CUDA off", "Выключить CUDA"),
    ("Turn on the local API", "Включить локальный API"),
    ("Uncensored", "Без цензуры"),
    ("Undo", "Вернуть"),
    ("Undo typing", "Отменить ввод"),
    ("Unfinished downloads", "Незаконченные загрузки"),
    ("Unpacking llama.cpp…", "Распаковываем llama.cpp…"),
    ("Unpin", "Открепить"),
    ("Unpin chat", "Открепить чат"),
    ("Up to 4B", "До 4B"),
    (
        "Up to {MAX_LABEL} characters; empty for its own name",
        "До {MAX_LABEL} знаков; пустое поле вернёт собственное название",
    ),
    ("Update", "Обновить"),
    ("Updates", "Обновления"),
    (
        "Use CUDA on the NVIDIA card (experimental)",
        "Использовать CUDA на карте NVIDIA (экспериментально)",
    ),
    ("Use a 4K context", "Взять контекст 4K"),
    ("Use a {context} context", "Взять контекст {context}"),
    (
        "Use https, or plain http to an IP address on your own network. Keys are kept in Windows Credential Manager and sent only to their server. Work offline stops all of it.",
        "Подойдёт адрес https или обычный http с IP-адресом в вашей сети. Ключи хранятся в диспетчере учётных данных Windows и отправляются только своему серверу. Работа без интернета отключает всё это.",
    ),
    ("Use the app's settings", "Взять настройки приложения"),
    (
        "Use {way}: it writes faster here",
        "Переключить на вариант «{way}»: здесь он пишет быстрее",
    ),
    ("Waiting for the server…", "Ждём сервер…"),
    (
        "Waits for {n} downloads",
        "Ждёт {n} загрузку|Ждёт {n} загрузки|Ждёт {n} загрузок",
    ),
    ("Weights", "Веса"),
    ("What can I help with?", "Чем помочь?"),
    (
        "When you go back to a long chat, the model reads it from here in seconds instead of reading the whole conversation again. Kept for chats over {tokens} tokens, at most {size} in all; the oldest go first. Clearing only makes those chats slower to answer the first time.",
        "Когда вы возвращаетесь к длинному чату, модель за секунды берёт его отсюда, а не читает заново. Хранятся чаты длиннее {tokens} токенов, всего не больше {size}; самые старые удаляются первыми. Если всё удалить, эти чаты лишь один раз ответят медленнее.",
    ),
    (
        "Whether a file fits is known once llama.cpp is installed. It comes with the first model you download.",
        "Поместится ли файл, станет известно, когда установится llama.cpp. Она скачается вместе с первой моделью.",
    ),
    ("Which model should answer?", "Какая модель будет отвечать?"),
    (
        "While you work in other programs",
        "Когда вы в других программах",
    ),
    ("Will it fit?", "Поместится?"),
    (
        "Windows could not ask where to save: {error}.",
        "Windows не смогла спросить, куда сохранить: {error}.",
    ),
    ("Work offline", "Работа без интернета"),
    ("Work offline is on", "Включена работа без интернета"),
    (
        "Work offline is on (Settings > Network).",
        "Включена работа без интернета (Настройки > Сеть).",
    ),
    (
        "Work offline is on, so nothing is sent to the server. Turn it off in Settings > Network to use remote models.",
        "Включена работа без интернета, поэтому серверу ничего не отправляется. Чтобы пользоваться моделями на серверах, выключите её в разделе Настройки > Сеть.",
    ),
    (
        "Work offline is on, so the token cannot be checked. Turn it off above first.",
        "Включена работа без интернета, поэтому проверить токен нельзя. Сначала выключите её выше.",
    ),
    (
        "Work offline is on, so updates cannot be checked.",
        "Включена работа без интернета, поэтому проверить обновления нельзя.",
    ),
    (
        "Work offline is on. Turn it off in Settings > Network to search Hugging Face.",
        "Включена работа без интернета. Чтобы искать на Hugging Face, выключите её в разделе Настройки > Сеть.",
    ),
    (
        "Works in every program while Litebrisk LLM is running.",
        "Работает в любой программе, пока запущен Litebrisk LLM.",
    ),
    (
        "Writes faster with {helper}",
        "Быстрее пишет с помощником {helper}",
    ),
    ("Writing three short replies", "Пишем три коротких ответа"),
    (
        "Written at {tps} tokens (word parts) a second",
        "Скорость ответа: {tps} токенов (частей слов) в секунду",
    ),
    ("Wrong memory estimate", "Неверная оценка памяти"),
    ("Yesterday", "Вчера"),
    ("You", "Вы"),
    ("You have the latest version.", "У вас последняя версия."),
    ("You moved the folder here.", "Вы перенесли папку сюда."),
    ("[image: {name}]", "[изображение: {name}]"),
    (
        "a key could not be made ({e})",
        "не удалось создать ключ ({e})",
    ),
    ("another model", "другая модель"),
    (
        "as good as the original, the slowest and largest",
        "не хуже оригинала, самое медленное и большое",
    ),
    ("by {author}", "автор: {author}"),
    ("card", "видеокарта"),
    ("card with helper", "видеокарта с помощником"),
    (
        "closer to the original, slower and larger",
        "ближе к оригиналу, но медленнее и больше",
    ),
    ("high thinking", "думает много"),
    (
        "llama.cpp could not load this model's image support, so it reads text only. Edit the message and remove the images, or choose another model.",
        "llama.cpp не смогла загрузить поддержку изображений этой модели, поэтому она читает только текст. Измените сообщение и уберите изображения или выберите другую модель.",
    ),
    (
        "llama.cpp is being installed. Wait for it to finish first.",
        "Устанавливается llama.cpp. Сначала дождитесь конца.",
    ),
    (
        "llama.cpp is not installed yet.",
        "llama.cpp ещё не установлена.",
    ),
    (
        "llama.cpp stopped before it could answer.",
        "llama.cpp остановилась, не успев ответить.",
    ),
    (
        "llama.cpp stopped unexpectedly (exit code {code}). Your next message starts it again.",
        "llama.cpp неожиданно остановилась (код завершения {code}). Следующее сообщение запустит её снова.",
    ),
    (
        "llama.cpp stopped while loading the model.",
        "llama.cpp остановилась при загрузке модели.",
    ),
    (
        "llama.cpp's last log lines are included, with file paths and your user name taken out.",
        "Приложены последние строки журнала llama.cpp, без путей к файлам и вашего имени пользователя.",
    ),
    ("low thinking", "думает мало"),
    ("medium thinking", "думает средне"),
    (
        "much smaller than the original and almost as good",
        "намного меньше оригинала и почти не хуже",
    ),
    ("no helper", "без помощника"),
    ("no key", "без ключа"),
    ("no thinking", "не думает"),
    ("not chat models: {count}", "не для чата: {count}"),
    ("not included: {names}", "не включены: {names}"),
    (
        "not supported by llama.cpp: {count}",
        "не поддерживаются llama.cpp: {count}",
    ),
    ("processor", "процессор"),
    ("processor with helper", "процессор с помощником"),
    (
        "takes the least memory, but answers are noticeably worse",
        "занимает меньше всего памяти, но отвечает заметно хуже",
    ),
    (
        "the graphics card could not load it, so it ran on the processor.",
        "видеокарта не смогла её загрузить, поэтому она работала на процессоре.",
    ),
    (
        "the helper could not be loaded with it.",
        "помощник не загрузился вместе с ней.",
    ),
    (
        "the key could not be read from Credential Manager ({e})",
        "не удалось прочитать ключ из диспетчера учётных данных ({e})",
    ),
    (
        "the key could not be saved in Credential Manager ({e})",
        "не удалось сохранить ключ в диспетчере учётных данных ({e})",
    ),
    ("the measurement failed: {e}.", "измерение не удалось: {e}."),
    ("the model", "модель"),
    ("the model was unloaded.", "модель выгрузили."),
    ("this kind of", "такого вида"),
    ("today", "сегодня"),
    ("too large: {count}", "слишком большие: {count}"),
    ("unknown", "неизвестен"),
    ("updated {when}", "обновлено {when}"),
    (
        "which shares this computer's memory",
        "с общей памятью компьютера",
    ),
    ("with a key", "с ключом"),
    ("with memory of its own", "с собственной памятью"),
    (
        "without files to download: {count}",
        "без файлов для скачивания: {count}",
    ),
    ("{at} of {total}", "{at} из {total}"),
    ("{card} on the graphics card", "{card} на видеокарте"),
    (
        "{card} on the graphics card and {memory} of memory",
        "{card} на видеокарте и {memory} памяти",
    ),
    ("{context} context", "контекст {context}"),
    ("{context}-token context", "контекст {context} токенов"),
    ("{count} downloads", "скачиваний: {count}"),
    ("{count} likes", "лайков: {count}"),
    ("{count} tokens", "токенов: {count}"),
    ("{done} of {total}", "{done} из {total}"),
    (
        "{drive} has {free} free; the folder needs {needed}.",
        "На диске с папкой {drive} свободно {free}, а нужно {needed}.",
    ),
    (
        "{error} Try again, or check the network.",
        "{error} Попробуйте снова или проверьте сеть.",
    ),
    (
        "{error}. Try New key.",
        "{error}. Попробуйте кнопку «Новый ключ».",
    ),
    ("{gb} GB", "{gb} ГБ"),
    (
        "{keys} could not be turned on: {error}.",
        "Не удалось включить {keys}: {error}.",
    ),
    ("{license} license", "лицензия {license}"),
    (
        "{license} · {downloads} downloads in the last month · {files} versions",
        "{license} · скачиваний за месяц: {downloads} · версий: {files}",
    ),
    ("{memory} of memory", "{memory} памяти"),
    ("{models}, {size} downloaded", "{models}, скачано {size}"),
    ("{model} on {host}", "{model} на {host}"),
    (
        "{model} runs on this computer. Nothing you type here leaves it.",
        "{model} работает на этом компьютере. Всё, что вы здесь пишете, остаётся на нём.",
    ),
    (
        "{model} runs on {server}. What you type here is sent to {host}.",
        "{model} работает на {server}. То, что вы здесь пишете, отправляется на {host}.",
    ),
    (
        "{name} ({size}) can help this model write faster: it guesses the next words and this model checks them.",
        "С {name} ({size}) эта модель может писать быстрее: помощник угадывает следующие слова, а она их проверяет.",
    ),
    (
        "{name} could help it write faster, but there is not enough memory for both at this context.{dropped}",
        "{name} могла бы ускорить её, но для обеих при таком контексте не хватает памяти.{dropped}",
    ),
    (
        "{name} could not be loaded (exit code {code}). The file may be damaged, or the model may need more memory than is free.",
        "Не удалось загрузить {name} (код завершения {code}). Возможно, файл повреждён или модели нужно больше памяти, чем свободно.",
    ),
    (
        "{name} does not fit in the memory that is free now. Close other programs, or pick a smaller file of this model in Discover.",
        "{name} не помещается в свободную сейчас память. Закройте другие программы или выберите в каталоге файл этой модели поменьше.",
    ),
    (
        "{name} does not read images. Choose a model marked Reads images in My models.",
        "{name} не читает изображения. Выберите в разделе «Мои модели» модель с пометкой «Читает изображения».",
    ),
    (
        "{name} guesses the next words and this model checks them: the same answers, written faster. It adds {size} to the memory above.{dropped}",
        "{name} угадывает следующие слова, а эта модель их проверяет: ответы те же, но пишутся быстрее. К памяти выше добавляется {size}.{dropped}",
    ),
    (
        "{name} helps it write faster.{dropped}",
        "{name} помогает ей писать быстрее.{dropped}",
    ),
    ("{name} is already in the list.", "{name} уже в списке."),
    ("{name} is answering", "{name} отвечает"),
    (
        "{name} is answering the local API",
        "{name} отвечает локальному API",
    ),
    (
        "{name} ran out of memory with a {context} context. A shorter context needs less; closing other programs frees more.",
        "{name} не хватило памяти с контекстом {context}. Более короткому контексту нужно меньше; ещё память освободится, если закрыть другие программы.",
    ),
    ("{name} ready", "{name} готова"),
    (
        "{name} was not attached: it could not be read in {seconds} seconds.",
        "{name}: не удалось приложить. Его не удалось прочитать за {seconds} секунд.",
    ),
    (
        "{name} was not attached: it has a password. Save a copy without one.",
        "{name}: не удалось приложить. Он защищён паролем. Сохраните копию без пароля.",
    ),
    (
        "{name} was not attached: it has more than {limit} MB of text.",
        "{name}: не удалось приложить. В нём больше {limit} МБ текста.",
    ),
    (
        "{name} was not attached: it is an old Office file or has a password. Save it as .docx without a password.",
        "{name}: не удалось приложить. Это старый файл Office или файл с паролем. Сохраните его как .docx без пароля.",
    ),
    (
        "{name} was not attached: it is damaged or cannot be read.",
        "{name}: не удалось приложить. Он повреждён или не читается.",
    ),
    (
        "{name} was not attached: it is larger than {limit} MB.",
        "{name}: не удалось приложить. Он больше {limit} МБ.",
    ),
    (
        "{name} was not attached: its pages are pictures, with no text in them.",
        "{name}: не удалось приложить. Его страницы — картинки, текста в них нет.",
    ),
    (
        "{name} was not attached: only text, PDF and Word (.docx) files can be read. An old text file may have to be saved as UTF-8 first.",
        "{name}: не удалось приложить. Читаются только текст, PDF и Word (.docx). Старый текстовый файл, возможно, нужно сначала сохранить в UTF-8.",
    ),
    (
        "{name} was not attached: there is no text in it.",
        "{name}: не удалось приложить. В нём нет текста.",
    ),
    (
        "{name} was not attached: {error}.",
        "{name}: не удалось приложить. {error}.",
    ),
    ("{name} · sent to {host}", "{name} · отправляется на {host}"),
    (
        "{name}'s file is damaged or incomplete, so llama.cpp cannot read it. Delete it and download it again, or import a whole copy.",
        "Файл модели {name} повреждён или неполон, поэтому llama.cpp не может его прочитать. Удалите её и скачайте заново или добавьте целую копию.",
    ),
    (
        "{name}: {missing} of {pages} pages are pictures, so the model will not see what they say.",
        "{name}: страниц-картинок {missing} из {pages}, что на них написано, модель не увидит.",
    ),
    ("{n} bytes", "{n} байт|{n} байта|{n} байт"),
    (
        "{n} chats deleted",
        "{n} чат удалён|{n} чата удалено|{n} чатов удалено",
    ),
    (
        "{n} chats selected",
        "Выбран {n} чат|Выбрано {n} чата|Выбрано {n} чатов",
    ),
    (
        "{n} days ago",
        "{n} день назад|{n} дня назад|{n} дней назад",
    ),
    (
        "{n} downloads stopped",
        "{n} загрузка остановлена|{n} загрузки остановлены|{n} загрузок остановлено",
    ),
    ("{n} files", "{n} файл|{n} файла|{n} файлов"),
    (
        "{n} images, not included",
        "{n} изображение, не вошло в файл|{n} изображения, не вошли в файл|{n} изображений, не вошли в файл",
    ),
    (
        "{n} larger models need more memory than this computer can give them.",
        "Ещё {n} модели нужно больше памяти, чем есть у этого компьютера.|Ещё {n} моделям нужно больше памяти, чем есть у этого компьютера.|Ещё {n} моделям нужно больше памяти, чем есть у этого компьютера.",
    ),
    ("{n} models", "{n} модель|{n} модели|{n} моделей"),
    (
        "{n} months ago",
        "{n} месяц назад|{n} месяца назад|{n} месяцев назад",
    ),
    (
        "{n} more uploads of this model",
        "Ещё {n} вариант этой модели|Ещё {n} варианта этой модели|Ещё {n} вариантов этой модели",
    ),
    (
        "{n} more waiting",
        "ещё {n} в очереди|ещё {n} в очереди|ещё {n} в очереди",
    ),
    ("{n} pages", "{n} страница|{n} страницы|{n} страниц"),
    (
        "{n} years ago",
        "{n} год назад|{n} года назад|{n} лет назад",
    ),
    (
        "{pool}, estimated: {parts}.\nFor a {context}-token context.",
        "{pool}, оценка: {parts}.\nПри контексте {context} токенов.",
    ),
    ("{size} of text", "{size} текста"),
    ("{speed} tok/s measured", "измерено {speed} ток/с"),
    (
        "{used} of {total} tokens. When it is full, the model no longer sees the oldest messages.",
        "{used} из {total} токенов. Когда память заполнится, модель перестанет видеть самые старые сообщения.",
    ),
    (
        "{way}: writes {write} tok/s, reads {read} tok/s, first word after {seconds} s",
        "{way}: пишет {write} ток/с, читает {read} ток/с, первое слово через {seconds} с",
    ),
    (
        "{when}, {version}: {speeds} tok/s",
        "{when}, {version}: {speeds} ток/с",
    ),
    (
        "{width} × {height} px. Click to open.",
        "{width} × {height} пикс. Нажмите, чтобы открыть.",
    ),
    ("× Will not fit", "× Не поместится"),
    ("✓ Runs well", "✓ Работает хорошо"),
];
