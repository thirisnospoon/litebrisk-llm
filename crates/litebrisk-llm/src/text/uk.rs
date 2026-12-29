//! Ukrainian. Sorted by the English phrase; forms of a count are one|few|many.

pub(super) const PHRASES: super::Table = &[
    (" (fastest)", " (найшвидше)"),
    (" It could not be saved.", " Результат не вдалося зберегти."),
    (
        " The graphics card borrows from the same memory, so this covers it too.",
        " Відеокарта бере пам’ять звідти ж, тому межа діє і на неї.",
    ),
    (
        " The graphics card's own memory comes on top.",
        " Власна пам’ять відеокарти рахується понад це.",
    ),
    (
        " The helper could not be loaded with it, so it runs alone until the app restarts.",
        " Помічник не завантажився разом із нею, тому до перезапуску програми вона працює сама.",
    ),
    (
        " This computer has driver {driver}: update it from nvidia.com first.",
        " На цьому комп’ютері драйвер {driver}: спочатку оновіть його з nvidia.com.",
    ),
    (" and ", " і "),
    (
        "! Runs with reduced settings",
        "! Працює з обмеженими налаштуваннями",
    ),
    (
        ", {share}% of the helper's guesses kept",
        ", прийнято {share}% здогадок помічника",
    ),
    (
        ". Runs on the processor: the graphics card could not load it",
        ". Працює на процесорі: відеокарта не змогла її завантажити",
    ),
    (
        ". Unloads after 30 min without a message",
        ". Вивантажиться через 30 хв без повідомлень",
    ),
    ("4B to 8B", "Від 4B до 8B"),
    ("9B to 20B", "Від 9B до 20B"),
    ("? Unknown", "? Невідомо"),
    (
        "A file llama.cpp needs could not be loaded. Installing llama.cpp again usually fixes this.",
        "Не вдалося завантажити файл, потрібний llama.cpp. Зазвичай допомагає встановити llama.cpp заново.",
    ),
    (
        "A message can carry {images} images and {documents} documents.",
        "До повідомлення можна додати зображень: {images}, документів: {documents}.",
    ),
    (
        "A message can carry {n} documents.",
        "До повідомлення можна додати {n} документ.|До повідомлення можна додати {n} документи.|До повідомлення можна додати {n} документів.",
    ),
    (
        "A message can carry {n} images.",
        "До повідомлення можна додати {n} зображення.|До повідомлення можна додати {n} зображення.|До повідомлення можна додати {n} зображень.",
    ),
    ("A model does not run", "Модель не запускається"),
    (
        "A model is downloading. Wait for it to finish or pause it first.",
        "Модель завантажується. Дочекайтеся кінця або призупиніть завантаження.",
    ),
    (
        "A reply is being written. Find the fastest settings when it is done.",
        "Модель пише відповідь. Запустіть добір, коли вона закінчить.",
    ),
    (
        "A reply is being written. Stop it or wait for it first.",
        "Модель пише відповідь. Зупиніть її або дочекайтеся кінця.",
    ),
    (
        "A request for another model loads it, unless a reply is being written. Requests that name no model use the loaded one.",
        "Запит до іншої моделі завантажує її, якщо зараз не пишеться відповідь. Запити без назви моделі йдуть до завантаженої.",
    ),
    ("A short look first: fast.", "Думає недовго: швидко."),
    ("About", "Про програму"),
    (
        "Above this line the model sees only your messages, shortened and without documents.",
        "Вище цієї лінії модель бачить лише ваші повідомлення, скорочені й без документів.",
    ),
    ("Add a model file", "Додати файл моделі"),
    ("Add a server", "Додати сервер"),
    ("Add a token", "Додати токен"),
    ("Add instructions", "Додати вказівки"),
    ("Add server", "Додати сервер"),
    ("Address", "Адреса"),
    ("Advanced", "Додатково"),
    (
        "Already have a model file? It stays where it is.",
        "Уже маєте файл моделі? Він залишиться на своєму місці.",
    ),
    (
        "An image of this message is missing from the data folder. Edit the message and attach it again.",
        "Зображення з цього повідомлення немає в папці даних. Змініть повідомлення і додайте його знову.",
    ),
    (
        "An update is already being checked or downloaded",
        "Оновлення вже перевіряється або завантажується",
    ),
    (
        "An update is downloading. Wait for it to finish first.",
        "Завантажується оновлення. Спочатку дочекайтеся кінця.",
    ),
    ("Animations", "Анімації"),
    (
        "Another copy of Litebrisk LLM is installing an update. Try again when it is done.",
        "Оновлення встановлює інша копія Litebrisk LLM. Спробуйте знову, коли вона закінчить.",
    ),
    (
        "Another model is being measured. One at a time.",
        "Зараз вимірюється інша модель. Лише по одній.",
    ),
    (
        "Another model is downloading. This one goes into the queue.",
        "Зараз завантажується інша модель. Ця стане в чергу.",
    ),
    (
        "Another program took the port llama.cpp was given. Send your message again.",
        "Порт, наданий llama.cpp, зайняла інша програма. Надішліть повідомлення ще раз.",
    ),
    (
        "Another program uses {keys}. Choose other keys in Settings > General.",
        "Сполучення {keys} зайняте іншою програмою. Виберіть інше в Налаштування > Загальні.",
    ),
    (
        "Another window of Litebrisk LLM is using the data folder {folder}.",
        "Папку даних {folder} використовує інше вікно Litebrisk LLM.",
    ),
    (
        "Answer on port 11434, without a key",
        "Відповідати на порту 11434 без ключа",
    ),
    ("Answers at once.", "Відповідає одразу."),
    (
        "Any program on this computer can use your models through it, without asking. Web pages cannot. It answers with the models in My models only: it cannot download, change or delete them, and it sees no chats.",
        "Через нього будь-яка програма на цьому комп’ютері може користуватися вашими моделями без дозволу. Вебсторінки не можуть. Він відповідає лише моделями з розділу «Мої моделі»: не може завантажувати, змінювати й видаляти їх і не бачить чатів.",
    ),
    ("Any size", "Будь-який розмір"),
    ("Appearance", "Вигляд"),
    (
        "Ask anything, or / for saved prompts",
        "Запитайте будь-що або введіть / для заготовок",
    ),
    (
        "Asking Hugging Face whether the token works",
        "Запитуємо в Hugging Face, чи працює токен",
    ),
    (
        "Asking the server for its models",
        "Запитуємо в сервера список моделей",
    ),
    (
        "Asking the server with this key",
        "Звертаємося до сервера з цим ключем",
    ),
    ("At reading pace", "У темпі читання"),
    ("Attach", "Додати"),
    (
        "Attach documents: text, PDF or Word. This model does not read images.",
        "Додати документи: текст, PDF чи Word. Зображень ця модель не читає.",
    ),
    (
        "Attach images or documents: text, PDF or Word",
        "Додати зображення або документи: текст, PDF чи Word",
    ),
    ("Automatic", "Автоматично"),
    ("Automatic ({size})", "Автоматично ({size})"),
    (
        "Automatic uses the graphics card when llama.cpp can, and the processor otherwise.",
        "Автоматично вибирається відеокарта, якщо llama.cpp вміє з нею працювати, інакше процесор.",
    ),
    (
        "Automatic uses {cards} ({how}) and the processor for what does not fit on it.",
        "Автоматично використовується {cards} ({how}), а що не вмістилося, працює на процесорі.",
    ),
    ("Balanced", "Баланс"),
    (
        "Balanced. Writing, summaries and everyday questions.",
        "Золота середина. Тексти, перекази та щоденні запитання.",
    ),
    (
        "Better answers than the small ones, and slower.",
        "Відповідає краще за маленькі, але повільніше.",
    ),
    ("Bring back the deleted chat", "Повернути видалений чат"),
    (
        "Bring this window up from any program",
        "Відкрити це вікно з будь-якої програми",
    ),
    (
        "CUDA could not start. It needs NVIDIA driver {driver} or newer and a GeForce 16, RTX 20 or newer card. Update the driver from nvidia.com, or turn CUDA off.",
        "CUDA не запустилася. Їй потрібні драйвер NVIDIA {driver} або новіший і карта GeForce 16, RTX 20 або новіша. Оновіть драйвер з nvidia.com або вимкніть CUDA.",
    ),
    (
        "CUDA is often faster than Vulkan on NVIDIA cards. It needs a GeForce 16, RTX 20 or newer card, NVIDIA driver {CUDA_MIN_DRIVER} or newer, and a 661 MB download (830 MB on disk). It has not been tested on NVIDIA hardware by the maintainers; if it fails, turn it off and report the problem from Settings > About.",
        "На картах NVIDIA CUDA часто швидша за Vulkan. Потрібні карта GeForce 16, RTX 20 або новіша, драйвер NVIDIA {CUDA_MIN_DRIVER} або новіший і завантаження 661 МБ (830 МБ на диску). Автори не перевіряли її на картах NVIDIA; якщо не запрацює, вимкніть її та повідомте про проблему в розділі Налаштування > Про програму.",
    ),
    ("Cancel", "Скасувати"),
    ("Catalog cache", "Кеш каталогу"),
    ("Change key", "Змінити ключ"),
    ("Change port", "Змінити порт"),
    (
        "Changes apply the next time a model loads.",
        "Зміни подіють під час наступного завантаження моделі.",
    ),
    ("Chat", "Чат"),
    (
        "Chat memory {percent}% full",
        "Пам’ять чату заповнена на {percent}%",
    ),
    ("Chat options", "Дії з чатом"),
    ("Chats", "Чати"),
    ("Chats and settings", "Чати й налаштування"),
    (
        "Chats can run on a model served by another computer or a service that speaks the OpenAI API: llama-server, LM Studio or vLLM on a stronger machine, or a hosted provider. What you type in those chats is sent to that server; chats on models in My models stay on this computer.",
        "Чат може працювати на моделі іншого комп’ютера або сервісу з API як в OpenAI: llama-server, LM Studio чи vLLM на потужнішій машині або платний сервіс. Те, що ви пишете в таких чатах, надсилається на цей сервер; чати на моделях із розділу «Мої моделі» залишаються на цьому комп’ютері.",
    ),
    (
        "Chats need llama.cpp, the program that runs models. Work offline is on, so it cannot be downloaded.",
        "Для чатів потрібна llama.cpp, програма, яка запускає моделі. Увімкнено роботу без інтернету, тому завантажити її не можна.",
    ),
    (
        "Chats need llama.cpp, the program that runs models: {size} from GitHub, downloaded once.",
        "Для чатів потрібна llama.cpp, програма, яка запускає моделі: {size} з GitHub, завантажується один раз.",
    ),
    ("Check for updates", "Перевіряти оновлення"),
    ("Check now", "Перевірити зараз"),
    (
        "Checking and installing Litebrisk LLM {version}…",
        "Перевіряємо та встановлюємо Litebrisk LLM {version}…",
    ),
    ("Checking for updates…", "Перевіряємо оновлення…"),
    ("Checking the file…", "Перевіряємо файл…"),
    ("Checking whether it fits...", "Перевіряємо, чи вміститься…"),
    ("Checking…", "Перевіряємо…"),
    ("Choose a model", "Вибрати модель"),
    (
        "Choose a model for this chat first.",
        "Спочатку виберіть модель для цього чату.",
    ),
    ("Choose several chats", "Вибрати кілька чатів"),
    ("Clear", "Видалити"),
    ("Clear filters", "Скинути фільтри"),
    ("Clear readings", "Видалити збережене"),
    ("Clear selection", "Зняти виділення"),
    ("Clear them below.", "Очищаються нижче."),
    ("Close", "Закрити"),
    ("Close (Esc)", "Закрити (Esc)"),
    (
        "Close what is open, or stop the reply",
        "Закрити відкрите або зупинити відповідь",
    ),
    ("Code", "Код"),
    ("Coding", "Для коду"),
    (
        "Compact model from Microsoft. Reasoning, math and long documents.",
        "Компактна модель Microsoft. Міркування, математика та довгі документи.",
    ),
    ("Context", "Контекст"),
    ("Context length", "Довжина контексту"),
    ("Continue", "Продовжити"),
    (
        "Copies everything to another folder or drive, checks the copy, then starts again from there and deletes the old folder. Imported models outside it stay where they are.",
        "Копіює все в іншу папку або на інший диск, перевіряє копію, запускається звідти й видаляє стару папку. Додані моделі поза папкою залишаються на місці.",
    ),
    ("Copy", "Копіювати"),
    (
        "Copying and checking: {done} of {total}",
        "Копіюємо й перевіряємо: {done} з {total}",
    ),
    (
        "Copying the database and switching to the new folder",
        "Копіюємо базу даних і перемикаємося на нову папку",
    ),
    (
        "Could not check for updates: {error}. Try again later.",
        "Не вдалося перевірити оновлення: {error}. Спробуйте пізніше.",
    ),
    ("Create a token", "Створити токен"),
    ("Creative", "Творчо"),
    (
        "Credential Manager refused the change ({e}).",
        "Диспетчер облікових даних відхилив зміну ({e}).",
    ),
    ("Custom", "Вручну"),
    (
        "Cut off: the app closed before the reply finished",
        "Обірвано: програма закрилася, не дописавши відповідь",
    ),
    ("Dark", "Темна"),
    ("Data folder", "Папка даних"),
    ("Delete", "Видалити"),
    ("Delete chat", "Видалити чат"),
    ("Delete model", "Видалити модель"),
    ("Delete project", "Видалити проєкт"),
    ("Delete prompt", "Видалити заготовку"),
    ("Delete the chosen chats", "Видалити вибрані чати"),
    (
        "Delete the ones you do not use in My models.",
        "Непотрібні видаляються в розділі «Мої моделі».",
    ),
    (
        "Delete the {size} downloaded",
        "Видалити завантажене ({size})",
    ),
    ("Delete this project?", "Видалити цей проєкт?"),
    (
        "Delete this project? Its {n} chats stay, outside any project.",
        "Видалити цей проєкт? Його {n} чат залишиться поза проєктами.|Видалити цей проєкт? Його {n} чати залишаться поза проєктами.|Видалити цей проєкт? Його {n} чатів залишаться поза проєктами.",
    ),
    (
        "Delete {n} chats",
        "Видалити {n} чат|Видалити {n} чати|Видалити {n} чатів",
    ),
    ("Delete {size}?", "Видалити {size}?"),
    ("Details", "Докладніше"),
    ("Discover", "Каталог"),
    (
        "Discover searches Hugging Face and shows whether each file fits before you download it.",
        "Каталог шукає на Hugging Face і показує, чи вміститься кожен файл, ще до завантаження.",
    ),
    ("Dismiss", "Сховати"),
    ("Download", "Завантажити"),
    ("Download {size}", "Завантажити {size}"),
    (
        "Download: {size}. Your models, chats and settings stay as they are.",
        "Розмір: {size}. Моделі, чати й налаштування залишаться як є.",
    ),
    ("Downloaded", "Завантажено"),
    (
        "Downloading Litebrisk LLM {version}: {done} of {total}",
        "Завантажуємо Litebrisk LLM {version}: {done} з {total}",
    ),
    (
        "Downloading llama.cpp, which runs models: {done} of {total}",
        "Завантажуємо llama.cpp, яка запускає моделі: {done} з {total}",
    ),
    (
        "Downloading the update: {percent}%",
        "Завантажуємо оновлення: {percent}%",
    ),
    (
        "Downloading {name}: {percent}%",
        "Завантажуємо {name}: {percent}%",
    ),
    ("Downloads", "Завантаження"),
    ("Earlier runs:", "Попередні вимірювання:"),
    ("Edit", "Змінити"),
    ("Edit instructions", "Змінити вказівки"),
    ("Edit prompt", "Змінити заготовку"),
    (
        "Editing your message. Sending replaces it and everything after it.",
        "Ви змінюєте своє повідомлення. Після надсилання воно й усе, що нижче, заміниться.",
    ),
    (
        "Enter saves, Shift+Enter adds a line.",
        "Enter зберігає, Shift+Enter додає рядок.",
    ),
    (
        "Enter saves, Shift+Enter adds a line. Applies from the next message.",
        "Enter зберігає, Shift+Enter починає новий рядок. Діє з наступного повідомлення.",
    ),
    (
        "Everything Litebrisk LLM keeps is in this folder.",
        "Усе, що зберігає Litebrisk LLM, лежить у цій папці.",
    ),
    (
        "Facts and code: keeps to the likeliest answer.",
        "Факти й код: тримається найімовірнішої відповіді.",
    ),
    ("Failed", "Не вдалося"),
    ("Fast", "Швидко"),
    (
        "Fast. Short questions and quick drafts.",
        "Швидка. Короткі запитання й чернетки.",
    ),
    ("File not found: {path}", "Файл не знайдено: {path}"),
    ("Find in this chat", "Знайти в цьому чаті"),
    ("Find more models", "Знайти ще моделі"),
    (
        "Find the fastest settings",
        "Дібрати найшвидші налаштування",
    ),
    ("Fits easily", "Вміщується із запасом"),
    (
        "Fits with a {context}-token context, so it keeps less of the chat in mind.",
        "Вміщується з контекстом {context} токенів, тому пам’ятає меншу частину чату.",
    ),
    (
        "For example: Answer briefly, in Ukrainian. You are a patient tutor.",
        "Наприклад: Відповідай коротко, українською. Ти терплячий репетитор.",
    ),
    (
        "For example: Translate into Ukrainian, keep the tone:",
        "Наприклад: Переклади українською, збережи тон:",
    ),
    (
        "For example: You review contracts for a small shop. Answer in Ukrainian.",
        "Наприклад: Ти перевіряєш договори для невеликої крамниці. Відповідай українською.",
    ),
    (
        "For hard problems: can think for minutes.",
        "Для складних задач: може думати хвилинами.",
    ),
    ("For most chats.", "Для більшості чатів."),
    ("For most questions.", "Для більшості запитань."),
    (
        "For replies that take 15 seconds or more. The notification shows nothing of the chat.",
        "Для відповідей, які тривають 15 секунд і більше. Із самого чату в сповіщенні нічого не видно.",
    ),
    ("Found by search", "Знайдено пошуком"),
    (
        "Free software under the GNU General Public License v3.0, with the additional term in NOTICE. Inference by llama.cpp.",
        "Вільна програма за ліцензією GNU General Public License v3.0 з додатковою умовою у файлі NOTICE. Моделі запускає llama.cpp.",
    ),
    ("Full quality", "Повна якість"),
    ("GB", "ГБ"),
    (
        "Gated models download with this account once you accept their terms on huggingface.co. The token is kept in Windows Credential Manager and sent only to huggingface.co.",
        "Моделі з обмеженим доступом завантажуються з цим обліковим записом, коли ви приймете їхні умови на huggingface.co. Токен зберігається в диспетчері облікових даних Windows і надсилається лише на huggingface.co.",
    ),
    ("General", "Загальні"),
    ("Get more models", "Завантажити інші моделі"),
    (
        "Go when the download finishes or you delete it.",
        "Зникають, коли завантаження завершено або видалено.",
    ),
    (
        "Go with their messages.",
        "Видаляються разом із повідомленнями.",
    ),
    ("Graphics card", "Відеокарта"),
    ("Graphics card with helper", "Відеокарта з помічником"),
    ("Helper model", "Модель-помічник"),
    ("Hide", "Сховати"),
    ("High", "Багато"),
    ("High quality", "Висока якість"),
    (
        "How much of the chat the model keeps in mind. Automatic takes the longest that fits the memory for models, up to {max}K tokens. Longer takes more memory; a model never gets more than it was trained for.",
        "Яку частину чату модель тримає в пам’яті. Автоматично береться найбільша, що вміщується в пам’ять для моделей, до {max}K токенів. Довший контекст займає більше пам’яті; модель ніколи не отримує більше, ніж розрахована.",
    ),
    ("How the model was compressed", "Як стиснуто модель"),
    ("Hugging Face account", "Обліковий запис Hugging Face"),
    (
        "Hugging Face did not accept this token. Check that it was copied whole and has read access.",
        "Hugging Face не прийняв цей токен. Перевірте, що його скопійовано повністю і він дає право читання.",
    ),
    (
        "Hugging Face lists this repository's files only for an account that may download them.",
        "Hugging Face показує файли цієї моделі лише обліковим записам, яким дозволено їх завантажувати.",
    ),
    (
        "Hugging Face refused the download. Accept the model's terms on its page on huggingface.co while signed in, then try again.",
        "Hugging Face відмовив у завантаженні. Увійдіть на huggingface.co, прийміть умови на сторінці моделі та спробуйте знову.",
    ),
    (
        "Hugging Face refused the download: this model needs an account. Add a token in Settings > Network.",
        "Hugging Face відмовив у завантаженні: для цієї моделі потрібен обліковий запис. Додайте токен у розділі Налаштування > Мережа.",
    ),
    (
        "Hugging Face shares this file only with an account that accepted the model's terms, so whether it fits cannot be read yet.",
        "Hugging Face віддає цей файл лише тим, хто прийняв умови моделі, тому поки не можна дізнатися, чи він вміститься.",
    ),
    (
        "Ideas and stories: more varied.",
        "Ідеї та оповідання: різноманітніше.",
    ),
    ("Images in chats", "Зображення в чатах"),
    ("Import", "Додати"),
    (
        "Imported, stays where it is",
        "Додана, лежить на своєму місці",
    ),
    ("Install CUDA support", "Встановити підтримку CUDA"),
    (
        "Install graphics card support",
        "Встановити підтримку відеокарти",
    ),
    ("Install llama.cpp again", "Встановити llama.cpp заново"),
    ("Installing the update", "Встановлюємо оновлення"),
    ("Instructions", "Вказівки"),
    (
        "Instructions for every chat in this project",
        "Вказівки для всіх чатів проєкту",
    ),
    ("Instructions for this chat", "Вказівки для цього чату"),
    (
        "Its author shares it with accounts that accept their terms. Accept them on its page on huggingface.co while signed in, then download here.",
        "Автор ділиться нею з тими, хто прийняв його умови. Увійдіть на huggingface.co, прийміть їх на сторінці моделі та завантажуйте тут.",
    ),
    (
        "Its start could not be read: {error}.",
        "Не вдалося прочитати початок файлу: {error}.",
    ),
    ("KB", "КБ"),
    ("Keep", "Залишити"),
    ("Keeps itself small.", "Сам не дає собі розростися."),
    (
        "Keeps what arrived. It can be resumed or deleted after.",
        "Завантажене збережеться. Потім його можна довантажити або видалити.",
    ),
    ("Key", "Ключ"),
    (
        "Key, if the server needs one",
        "Ключ, якщо він потрібен серверу",
    ),
    (
        "Known once llama.cpp, which runs models, is installed: open a chat to install it.",
        "Стане відомо, коли встановиться llama.cpp, яка запускає моделі. Щоб встановити її, відкрийте чат.",
    ),
    ("Language", "Мова"),
    (
        "Largest. The best answers here, and the slowest.",
        "Найбільша. Найкращі відповіді з цих моделей і найповільніша.",
    ),
    ("Last 30 days", "Останні 30 днів"),
    ("Last 7 days", "Останні 7 днів"),
    ("Later", "Пізніше"),
    (
        "Left out because they will not run here · {reasons}",
        "Приховано, бо тут не запустяться · {reasons}",
    ),
    ("License not stated", "Ліцензію не вказано"),
    ("Light", "Світла"),
    (
        "Litebrisk LLM cannot open its data folder",
        "Litebrisk LLM не може відкрити папку даних",
    ),
    (
        "Litebrisk LLM cannot open its database",
        "Litebrisk LLM не може відкрити базу даних",
    ),
    (
        "Litebrisk LLM connects to the internet only to download something you asked for, such as llama.cpp from github.com. It sends nothing about you or your chats.",
        "Litebrisk LLM виходить в інтернет, лише щоб завантажити те, що ви попросили, наприклад llama.cpp з github.com. Про вас і ваші чати нічого не надсилається.",
    ),
    (
        "Litebrisk LLM is already running",
        "Litebrisk LLM уже запущено",
    ),
    (
        "Litebrisk LLM starts again from the new folder when the copy is checked. Until then the old folder stays in use, so cancelling or a crash loses nothing.",
        "Коли копію перевірено, Litebrisk LLM запускається заново з нової папки. До цього використовується стара, тому скасування чи збій нічого не зіпсують.",
    ),
    (
        "Litebrisk LLM {version} is available",
        "Вийшла Litebrisk LLM {version}",
    ),
    (
        "Litebrisk LLM {version} is installed",
        "Litebrisk LLM {version} встановлено",
    ),
    (
        "Litebrisk LLM {version} is installed. Restart to use it; chats and models stay as they are.",
        "Litebrisk LLM {version} встановлено. Перезапустіть, щоб почати користуватися; чати й моделі залишаться як є.",
    ),
    (
        "Loading it on the graphics card",
        "Завантажуємо на відеокарту",
    ),
    (
        "Loading it on the graphics card with its helper",
        "Завантажуємо на відеокарту разом із помічником",
    ),
    ("Loading it on the processor", "Завантажуємо на процесор"),
    (
        "Loading it on the processor with its helper",
        "Завантажуємо на процесор разом із помічником",
    ),
    ("Loading the model…", "Завантажуємо модель…"),
    (
        "Loading the model… {percent}%",
        "Завантажуємо модель… {percent}%",
    ),
    ("Loading {name}…", "Завантажуємо {name}…"),
    (
        "Loading {name}… {percent}%",
        "Завантажуємо {name}… {percent}%",
    ),
    (
        "Loads the model alone and with its helper, and times three short replies each way. Takes a few minutes.",
        "Завантажує модель окремо й разом із помічником і щоразу засікає час трьох коротких відповідей. Триватиме кілька хвилин.",
    ),
    (
        "Loads the model and times three short replies. Takes a minute or two.",
        "Завантажує модель і засікає час трьох коротких відповідей. Триватиме хвилину чи дві.",
    ),
    (
        "Loads the model on the graphics card and on the processor, and times three short replies each way. Takes a few minutes.",
        "Завантажує модель на відеокарту й на процесор і щоразу засікає час трьох коротких відповідей. Триватиме кілька хвилин.",
    ),
    (
        "Loads the model on the graphics card, on the processor, and with its helper, and times three short replies each way. Takes a few minutes.",
        "Завантажує модель на відеокарту, на процесор і разом із помічником і щоразу засікає час трьох коротких відповідей. Триватиме кілька хвилин.",
    ),
    ("Local API", "Локальний API"),
    (
        "Looking for models that run on this computer…",
        "Шукаю моделі, які працюватимуть на цьому комп’ютері…",
    ),
    ("Low", "Мало"),
    ("MB", "МБ"),
    (
        "Measured {when} at a context of {context} tokens.",
        "Виміряно {when} за контексту {context} токенів.",
    ),
    (
        "Measured {when} with {helper} at a context of {context} tokens.",
        "Виміряно {when} на {helper} за контексту {context} токенів.",
    ),
    (
        "Measuring the speed of {name}",
        "Вимірюємо швидкість {name}",
    ),
    ("Measuring…", "Рахуємо…"),
    ("Medium", "Середньо"),
    ("Memory", "Пам’ять"),
    ("Memory for models", "Пам’ять для моделей"),
    (
        "Menus and pages fade in and the text cursor moves smoothly. Off when animation effects are off in Windows.",
        "Меню й сторінки з’являються плавно, курсор у тексті рухається м’яко. Якщо ефекти анімації вимкнено у Windows, їх немає й тут.",
    ),
    ("Model", "Модель"),
    ("Model for new chats", "Модель для нових чатів"),
    ("Models", "Моделі"),
    (
        "Models from Hugging Face that run on this computer. Searching sends your words to huggingface.co.",
        "Моделі з Hugging Face, які працюватимуть на цьому комп’ютері. Слова пошуку надсилаються на huggingface.co.",
    ),
    (
        "Models may use {limit} of this computer's {total} of memory; {free} is free now. Change it in Settings > Models.",
        "Моделям доступно {limit} із {total} пам’яті цього комп’ютера; зараз вільно {free}. Змінити можна в розділі Налаштування > Моделі.",
    ),
    (
        "Models may use {limit} of this computer's {total}, which leaves {left} for Windows and other programs.",
        "Моделям доступно {limit} із {total} цього комп’ютера; {left} залишається Windows та іншим програмам.",
    ),
    (
        "Models run on the processor only. Slower, and the graphics card stays free for other programs.",
        "Моделі працюють лише на процесорі. Це повільніше, зате відеокарта вільна для інших програм.",
    ),
    (
        "Models run on this computer, offline. Nothing you type leaves it. You can add or remove models later.",
        "Моделі працюють на цьому комп’ютері, без інтернету. Усе, що ви пишете, залишається тут. Моделі можна додати або видалити пізніше.",
    ),
    (
        "Models that read images run without a helper.",
        "Моделі, які читають зображення, працюють без помічника.",
    ),
    (
        "Models you download or add appear here.",
        "Тут з’являться моделі, які ви завантажите або додасте.",
    ),
    (
        "More than the {limit} for models. Raise it in Settings > Models.",
        "Більше, ніж {limit} для моделей. Збільшити можна в розділі Налаштування > Моделі.",
    ),
    (
        "More than the {total} this computer has.",
        "Більше, ніж {total} цього комп’ютера.",
    ),
    ("Most downloaded", "За завантаженнями"),
    ("Most liked", "За вподобаннями"),
    ("Move", "Перенести"),
    ("Move here", "Перенести сюди"),
    ("Move to a new project", "Перенести в новий проєкт"),
    ("Move to another folder", "Перенести в іншу папку"),
    ("Move to {name}", "Перенести в {name}"),
    (
        "Move {size} to {folder}? A loaded model stops while the folder is copied.",
        "Перенести {size} у {folder}? На час копіювання завантажена модель зупиниться.",
    ),
    ("Moving the data folder", "Переносимо папку даних"),
    ("My models", "Мої моделі"),
    (
        "My models is measuring a model's speed. Send again when it is done, or stop it there.",
        "У розділі «Мої моделі» вимірюється швидкість моделі. Надішліть знову, коли закінчиться, або зупиніть вимірювання там.",
    ),
    ("My server", "Мій сервер"),
    ("Name", "Назва"),
    ("Needs account", "Потрібен обліковий запис"),
    ("Needs an account", "Потрібен обліковий запис"),
    ("Network", "Мережа"),
    ("Network settings", "Налаштування мережі"),
    ("New chat", "Новий чат"),
    ("New key", "Новий ключ"),
    (
        "New key; leave empty for none",
        "Новий ключ; залиште порожнім, якщо не потрібен",
    ),
    ("New project", "Новий проєкт"),
    ("New prompt", "Нова заготовка"),
    ("Newest", "Спочатку нові"),
    ("Next control", "До наступного елемента"),
    ("Next match", "Наступний збіг"),
    ("Next match (Enter)", "Наступний збіг (Enter)"),
    ("Next version", "Наступний варіант"),
    (
        "No chat contains “{query}”.",
        "У жодному чаті немає «{query}».",
    ),
    ("No command matches.", "Такої команди немає."),
    (
        "No connections at all. Models and llama.cpp already on this computer keep working.",
        "Жодних з’єднань. Моделі та llama.cpp, які вже є на комп’ютері, працюватимуть далі.",
    ),
    ("No files to download", "Немає файлів для завантаження"),
    (
        "No graphics card was found, so models run on the processor.",
        "Відеокарту не знайдено, тому моделі працюють на процесорі.",
    ),
    (
        "No helper: it takes a much smaller model of the same family, and none of yours is one.",
        "Помічника немає: ним може бути значно менша модель тієї ж родини, а серед ваших такої немає.",
    ),
    (
        "No starred replies. Click the star under a reply to keep it here.",
        "Обраних відповідей немає. Натисніть зірочку під відповіддю, і вона залишиться тут.",
    ),
    (
        "No starred reply contains “{query}”.",
        "У жодній обраній відповіді немає «{query}».",
    ),
    ("None saved", "Поки нічого"),
    (
        "None yet. New chat starts one here, and Move to in a chat's menu brings one in.",
        "Поки немає. Кнопка «Новий чат» почне чат тут, а «Перенести» в меню чату додасть уже розпочатий.",
    ),
    ("Not a chat model", "Не для чату"),
    (
        "Not enough free space: the queue needs {needed} more and the drive has {free} free.",
        "Бракує місця: усій черзі потрібно ще {needed}, а на диску вільно {free}.",
    ),
    ("Not found", "Не знайдено"),
    ("Not supported by llama.cpp", "Не підтримується llama.cpp"),
    (
        "Nothing found here runs on this computer. Try other words or a smaller size.",
        "Зі знайденого на цьому комп’ютері нічого не запуститься. Спробуйте інші слова або менший розмір.",
    ),
    (
        "Nothing on Hugging Face matches. Try other words or fewer filters.",
        "На Hugging Face нічого не знайшлося. Спробуйте інші слова або менше фільтрів.",
    ),
    (
        "Nothing was changed. Download the release from GitHub and check it against SHA256SUMS.",
        "Нічого не змінилося. Завантажте випуск із GitHub і звірте його із SHA256SUMS.",
    ),
    (
        "Nothing was changed. Fix the problem above, for example by connecting the drive that holds the folder, and start Litebrisk LLM again.",
        "Нічого не змінилося. Усуньте проблему, наприклад під’єднайте диск із цією папкою, і запустіть Litebrisk LLM знову.",
    ),
    (
        "Nothing was changed. The database is app.sqlite3 in the data folder.",
        "Нічого не змінилося. База даних зберігається у файлі app.sqlite3 у папці даних.",
    ),
    (
        "Notify me when a long reply is done",
        "Сповіщати, коли довга відповідь готова",
    ),
    ("Off", "Вимк."),
    (
        "Off: this model writes alone.",
        "Вимкнено: ця модель пише сама.",
    ),
    ("Older", "Раніше"),
    ("On Hugging Face", "На Hugging Face"),
    (
        "Once a day at most, when Litebrisk LLM starts, it asks github.com for the latest version. Nothing is downloaded or installed until you click Update.",
        "Не частіше разу на день, під час запуску, Litebrisk LLM дізнається в github.com останню версію. Нічого не завантажується і не встановлюється, доки ви не натиснете «Оновити».",
    ),
    (
        "Only programs on this computer can connect, and only with the key; web pages cannot. New key stops the old one from working.",
        "Під’єднатися можуть лише програми на цьому комп’ютері й лише з ключем; вебсторінки не можуть. Після кнопки «Новий ключ» старий перестає працювати.",
    ),
    (
        "Only the last {limit} are listed. Type words to find the others.",
        "Показано лише останні {limit}. Щоб знайти решту, введіть слова з них.",
    ),
    (
        "Only this model. Changes apply the next time it loads; the memory bar above shows the new estimate.",
        "Лише для цієї моделі. Зміни подіють під час наступного завантаження; смуга пам’яті вище показує нову оцінку.",
    ),
    (
        "Only {free} free now: close other programs before you load it.",
        "Зараз вільно лише {free}: закрийте інші програми, перш ніж завантажувати її.",
    ),
    ("Open My models", "Відкрити «Мої моделі»"),
    ("Open in File Explorer", "Відкрити у Провіднику"),
    ("Open on GitHub", "Відкрити на GitHub"),
    ("Open on Hugging Face", "Відкрити на Hugging Face"),
    ("Open the project page", "Відкрити сторінку проєкту"),
    ("Open the release page", "Відкрити сторінку випуску"),
    (
        "Open {section} settings",
        "Відкрити налаштування: {section}",
    ),
    (
        "OpenAI's open model. Large, but only a small part of it works per word, so it is fast.",
        "Відкрита модель OpenAI. Велика, але на кожне слово працює лише мала її частина, тому швидка.",
    ),
    (
        "Opens an issue on GitHub with a description of this computer that you see first. It holds no file paths, no user name and nothing from your chats.",
        "Відкриває звернення на GitHub з описом цього комп’ютера, який ви спочатку побачите. У ньому немає шляхів до файлів, імені користувача й нічого з ваших чатів.",
    ),
    ("Other keys", "Інші клавіші"),
    (
        "Other programs on this computer, such as editors, scripts and chat apps, can use your models through an OpenAI-compatible API. What they send and receive is not saved in your chats.",
        "Інші програми на цьому комп’ютері, наприклад редактори, скрипти й чати, можуть користуватися вашими моделями через API як в OpenAI. Те, що вони надсилають і отримують, не зберігається у ваших чатах.",
    ),
    ("Over 20B", "Понад 20B"),
    ("Overhead", "Службове"),
    ("Own", "власна"),
    (
        "Own settings: {settings}",
        "Власні налаштування: {settings}",
    ),
    (
        "Part of it runs on the processor, which is slower.",
        "Частина працює на процесорі, а він повільніший.",
    ),
    ("Paste text or a picture", "Вставити текст або зображення"),
    ("Pause", "Пауза"),
    ("Pause all", "Призупинити все"),
    ("Paused, {amount}", "Пауза, {amount}"),
    ("Pick a model to start", "Виберіть першу модель"),
    ("Picked for this computer", "Дібрано для цього комп’ютера"),
    ("Pin", "Закріпити"),
    ("Pin chat", "Закріпити чат"),
    ("Port", "Порт"),
    ("Port 11434", "Порт 11434"),
    (
        "Port 11434 could not be opened: {reason}.",
        "Не вдалося відкрити порт 11434: {reason}.",
    ),
    (
        "Port {port} cannot be used: {reason}. Another local model server may be running; stop it, then turn this on again.",
        "Порт {port} використати не можна: {reason}. Можливо, запущено інший локальний сервер моделей; зупиніть його й увімкніть знову.",
    ),
    (
        "Port {port} cannot be used: {reason}. Pick another port below.",
        "Порт {port} використати не можна: {reason}. Виберіть інший порт нижче.",
    ),
    (
        "Portable: the folder sits next to the program.",
        "Переносна копія: папка лежить поруч із програмою.",
    ),
    ("Precise", "Точно"),
    ("Previous control", "До попереднього елемента"),
    ("Previous match", "Попередній збіг"),
    (
        "Previous match (Shift+Enter)",
        "Попередній збіг (Shift+Enter)",
    ),
    ("Previous version", "Попередній варіант"),
    ("Processor only", "Лише процесор"),
    ("Processor only with helper", "Лише процесор із помічником"),
    ("Project name", "Назва проєкту"),
    (
        "Reading the conversation… {percent}%",
        "Модель читає листування… {percent}%",
    ),
    ("Reading the list of files…", "Читаємо список файлів…"),
    (
        "Reading the start of the file to see whether it fits…",
        "Читаємо початок файлу, щоб дізнатися, чи він вміститься…",
    ),
    (
        "Reading what Windows says about this computer…",
        "Дізнаємося у Windows про цей комп’ютер…",
    ),
    ("Reading your message…", "Модель читає повідомлення…"),
    (
        "Reading {n} files",
        "Читаємо {n} файл|Читаємо {n} файли|Читаємо {n} файлів",
    ),
    (
        "Reading {n} files…",
        "Читаємо {n} файл…|Читаємо {n} файли…|Читаємо {n} файлів…",
    ),
    ("Reads images", "Читає зображення"),
    ("Reads images, +{size}", "Читає зображення, +{size}"),
    ("Reasoning", "Міркує"),
    (
        "Recommended for this computer",
        "Радимо для цього комп’ютера",
    ),
    ("Redo typing", "Повторити введення"),
    ("Refresh models", "Оновити список моделей"),
    ("Refreshing…", "Оновлюємо…"),
    ("Regenerate", "Відповісти заново"),
    (
        "Remote models are sent text only. Remove the images, or choose a model in My models marked Reads images.",
        "Моделям на серверах надсилається лише текст. Приберіть зображення або виберіть у розділі «Мої моделі» модель із позначкою «Читає зображення».",
    ),
    ("Remote servers", "Віддалені сервери"),
    ("Remove", "Прибрати"),
    ("Remove document", "Прибрати документ"),
    (
        "Remove from list (the file stays)",
        "Прибрати зі списку (файл залишиться)",
    ),
    ("Remove from projects", "Прибрати з проєктів"),
    ("Remove from {name}", "Прибрати з {name}"),
    ("Remove image", "Прибрати зображення"),
    ("Remove server", "Прибрати сервер"),
    ("Remove the star", "Прибрати з обраного"),
    ("Remove token", "Видалити токен"),
    (
        "Removing a server removes its key and models. Its chats stay, with no model until you pick one.",
        "Разом із сервером видаляються його ключ і моделі. Чати залишаться, але без моделі, доки ви не виберете іншу.",
    ),
    ("Rename", "Перейменувати"),
    ("Rename chat", "Перейменувати чат"),
    ("Rename project", "Перейменувати проєкт"),
    ("Report", "Повідомити"),
    ("Report a problem", "Повідомити про проблему"),
    ("Restart now", "Перезапустити"),
    ("Resume", "Продовжити"),
    ("Resume all", "Продовжити все"),
    ("Resume download", "Продовжити завантаження"),
    (
        "Resume download ({size})",
        "Продовжити завантаження ({size})",
    ),
    ("Roleplay", "Рольові ігри"),
    ("Rough", "Чорнове"),
    ("Run again", "Виміряти знову"),
    ("Run models on", "Де запускати моделі"),
    ("Run on", "Де запускати"),
    (
        "Runs on {server}. Messages in this chat are sent to {host}.",
        "Працює на {server}. Повідомлення цього чату надсилаються на {host}.",
    ),
    ("Runs the models.", "На ній працюють моделі."),
    ("Same as app ({value})", "Як у програмі ({value})"),
    ("Save", "Зберегти"),
    ("Save as Markdown…", "Зберегти як Markdown…"),
    ("Save as Word…", "Зберегти як Word…"),
    ("Save instructions", "Зберегти вказівки"),
    ("Save key", "Зберегти ключ"),
    ("Save token", "Зберегти токен"),
    ("Saved readings", "Прочитані довгі чати"),
    ("Saved readings of long chats", "Прочитані довгі чати"),
    (
        "Search Hugging Face, for example qwen, llama or mistral",
        "Пошук на Hugging Face, наприклад qwen, llama або mistral",
    ),
    ("Search chats", "Пошук у чатах"),
    ("Search commands", "Пошук команд"),
    ("Search failed: {error}.", "Пошук не вдався: {error}."),
    ("Searching Hugging Face…", "Шукаємо на Hugging Face…"),
    ("Searching…", "Шукаємо…"),
    ("Send (Enter)", "Надіслати (Enter)"),
    ("Send the message", "Надіслати повідомлення"),
    (
        "Sent before each chat's own instructions. Use them for what the chats share: a role, a language, background the model should know.",
        "Надсилаються перед вказівками самого чату. Підходять для спільного: роль, мова, що моделі треба знати.",
    ),
    ("Server", "Сервер"),
    ("Set by hand", "Налаштувати вручну"),
    (
        "Set by the LITEBRISK_LLM_DATA environment variable.",
        "Задано змінною середовища LITEBRISK_LLM_DATA.",
    ),
    ("Settings", "Налаштування"),
    (
        "Settings could not be saved ({reason}). The change applies until Litebrisk LLM is closed.",
        "Не вдалося зберегти налаштування ({reason}). Зміна діє, доки Litebrisk LLM не закрито.",
    ),
    ("Settings for this model", "Налаштування цієї моделі"),
    ("Shared memory", "Спільна пам’ять"),
    (
        "Shortcut that brings this window up",
        "Сполучення клавіш, яке відкриває це вікно",
    ),
    (
        "Shorten it, attach less, or choose a model with a longer context.",
        "Скоротіть його, додайте менше або виберіть модель із довшим контекстом.",
    ),
    ("Show", "Показати"),
    ("Show all chats", "Показати всі чати"),
    ("Show in folder", "Показати в папці"),
    ("Show more", "Показати ще"),
    ("Show starred replies", "Показати обрані відповіді"),
    ("Show {hidden} more", "Показати ще {hidden}"),
    (
        "Show {n} more versions",
        "Показати ще {n} версію|Показати ще {n} версії|Показати ще {n} версій",
    ),
    (
        "Signed in to Hugging Face as {name}.",
        "Ви увійшли в Hugging Face як {name}.",
    ),
    ("Skip this version", "Пропустити цю версію"),
    ("Slower than reading", "Повільніше за читання"),
    (
        "Smallest and quickest. Simple questions and short replies.",
        "Найменша й найшвидша. Прості запитання й короткі відповіді.",
    ),
    (
        "Some editor extensions and chat apps only know the /api/chat and /api/generate style on 127.0.0.1:11434 and send no key. The app can answer them too.",
        "Деякі розширення редакторів і чати знають лише запити виду /api/chat та /api/generate на 127.0.0.1:11434 і не надсилають ключ. Програма може відповідати і їм.",
    ),
    (
        "Some models, such as Llama and Gemma, download only for a Hugging Face account whose owner accepted their terms. To use them, create a token with read access on huggingface.co and paste it here. It is kept in Windows Credential Manager and sent only to huggingface.co.",
        "Деякі моделі, наприклад Llama та Gemma, завантажуються лише з обліковим записом Hugging Face, власник якого прийняв їхні умови. Щоб ними користуватися, створіть на huggingface.co токен із правом читання і вставте його сюди. Він зберігається в диспетчері облікових даних Windows і надсилається лише на huggingface.co.",
    ),
    ("Something else", "Інше"),
    ("Speed", "Швидкість"),
    ("Star this reply", "До обраного"),
    ("Starred reply", "Обрана відповідь"),
    ("Start a chat", "Почати чат"),
    ("Start a new line", "Новий рядок"),
    ("Stop", "Зупинити"),
    ("Stop (Esc)", "Зупинити (Esc)"),
    ("Stop reading", "Зупинити читання"),
    ("Stop the reply", "Зупинити відповідь"),
    (
        "Stop the reply or wait for it to change the model",
        "Щоб змінити модель, зупиніть відповідь або дочекайтеся її кінця",
    ),
    ("Stopped", "Зупинено"),
    ("Stopping the loaded model", "Зупиняємо завантажену модель"),
    ("Storage", "Сховище"),
    (
        "Strong all-rounder. Slow without a graphics card.",
        "Сильна й різнобічна. Без відеокарти повільна.",
    ),
    ("Style", "Стиль"),
    ("Suggested", "Радимо"),
    (
        "Switch to that window, or close it and start Litebrisk LLM again.",
        "Перейдіть у те вікно або закрийте його і запустіть Litebrisk LLM знову.",
    ),
    ("System", "Як у Windows"),
    (
        "System follows the Windows setting and changes with it.",
        "«Як у Windows» відповідає налаштуванню Windows і змінюється разом із ним.",
    ),
    ("TB", "ТБ"),
    ("Take out of the queue", "Прибрати з черги"),
    (
        "Take out of the queue and delete what arrived",
        "Прибрати з черги та видалити завантажене",
    ),
    ("Takes most of the memory", "Займе майже всю пам’ять"),
    (
        "Text you send often. Type / in the empty message box to put it there; the list shows its first line.",
        "Текст, який ви часто надсилаєте. Введіть / у порожньому полі повідомлення, щоб його вставити; у списку видно перший рядок.",
    ),
    ("That does not look like a key.", "Це не схоже на ключ."),
    (
        "That is not a Hugging Face token. Copy it again from huggingface.co.",
        "Це не токен Hugging Face. Скопіюйте його ще раз із huggingface.co.",
    ),
    (
        "The Hugging Face token could not be read from Credential Manager ({error}), so gated models cannot be downloaded.",
        "Не вдалося прочитати токен Hugging Face з диспетчера облікових даних ({error}), тому моделі з обмеженим доступом завантажити не можна.",
    ),
    (
        "The attached files are still being read.",
        "Додані файли ще читаються.",
    ),
    ("The change was not saved: {e}.", "Зміну не збережено: {e}."),
    (
        "The chat could not be deleted: {error}.",
        "Не вдалося видалити чат: {error}.",
    ),
    (
        "The chat could not be moved: {error}.",
        "Не вдалося перенести чат: {error}.",
    ),
    ("The chat could not be read", "Не вдалося прочитати чат"),
    (
        "The chat could not be read: {error}.",
        "Не вдалося прочитати чат: {error}.",
    ),
    ("The chat could not be saved", "Не вдалося зберегти чат"),
    (
        "The chat could not be saved: {e}.",
        "Не вдалося зберегти чат: {e}.",
    ),
    (
        "The chat list could not be read: {error}.",
        "Не вдалося прочитати список чатів: {error}.",
    ),
    (
        "The chat no longer fits the model's context. Above this line it sees only your messages, shortened.",
        "Чат не вміщується в контекст моделі. Вище цієї риски вона бачить лише ваші повідомлення, скорочені.",
    ),
    (
        "The chat no longer fits the model's context. Start a new chat, or choose a longer context in Settings > Models.",
        "Чат більше не вміщується в контекст моделі. Почніть новий чат або виберіть довший контекст у розділі Налаштування > Моделі.",
    ),
    (
        "The chats could not be deleted: {error}.",
        "Не вдалося видалити чати: {error}.",
    ),
    (
        "The data folder is now {here}. The app did not write {files}, so they stayed in {old}.",
        "Папка даних тепер {here}. У старій папці {old} залишилося те, що записала не програма: {files}.",
    ),
    (
        "The data folder is now {here}. The old folder was deleted.",
        "Папка даних тепер {here}. Стару папку видалено.",
    ),
    ("The file", "Файл"),
    (
        "The file changed since it was added: {path}",
        "Файл змінився відтоді, як його додали: {path}",
    ),
    (
        "The file dialog could not open: {error}.",
        "Не вдалося відкрити вікно вибору файлу: {error}.",
    ),
    (
        "The file of {model} was moved, deleted or replaced, so it cannot answer.",
        "Файл моделі {model} переміщено, видалено або замінено, тому вона не може відповідати.",
    ),
    (
        "The folder was copied, but Litebrisk LLM could not start again ({e}). Close it and start it again to finish the move.",
        "Папку скопійовано, але Litebrisk LLM не змогла запуститися заново ({e}). Закрийте її та запустіть знову, щоб закінчити перенесення.",
    ),
    (
        "The folder was not moved: {error}.",
        "Папку не перенесено: {error}.",
    ),
    (
        "The instructions could not be saved: {error}.",
        "Не вдалося зберегти вказівки: {error}.",
    ),
    (
        "The key could not be saved in Credential Manager ({error}), so the server was not added.",
        "Не вдалося зберегти ключ у диспетчері облікових даних ({error}), тому сервер не додано.",
    ),
    (
        "The knowledge of a 30B model at nearly the speed of a 3B one. Needs the memory of the 30B.",
        "Знання моделі 30B майже зі швидкістю моделі 3B. Пам’яті потрібно як для 30B.",
    ),
    (
        "The larger ones answer better, the smaller ones faster.",
        "Великі відповідають краще, маленькі швидше.",
    ),
    (
        "The local API could not start: {reason}.",
        "Не вдалося запустити локальний API: {reason}.",
    ),
    (
        "The local API is answering with this model. Try again when it is done.",
        "Локальний API відповідає цією моделлю. Спробуйте ще раз, коли він закінчить.",
    ),
    (
        "The local API is answering with {name}. Send again when it is done, or switch this chat to {name}.",
        "Локальний API відповідає моделлю {name}. Надішліть знову, коли закінчить, або перемкніть цей чат на {name}.",
    ),
    (
        "The message could not be saved",
        "Не вдалося зберегти повідомлення",
    ),
    ("The model", "Модель"),
    (
        "The model choice was not saved: {error}.",
        "Вибір моделі не збережено: {error}.",
    ),
    (
        "The model could not be added: {error}.",
        "Не вдалося додати модель: {error}.",
    ),
    (
        "The model could not be deleted: {error}.",
        "Не вдалося видалити модель: {error}.",
    ),
    (
        "The model could not be removed: {error}.",
        "Не вдалося прибрати модель: {error}.",
    ),
    (
        "The model could not be saved: {error}.",
        "Не вдалося зберегти модель: {error}.",
    ),
    (
        "The model kept writing the same text, so the reply was stopped. Regenerate it, or try a larger model.",
        "Модель повторювала той самий текст, тому відповідь зупинено. Попросіть відповісти заново або візьміть більшу модель.",
    ),
    (
        "The model list could not be read: {error}.",
        "Не вдалося прочитати список моделей: {error}.",
    ),
    (
        "The model list was not saved: {e}.",
        "Список моделей не збережено: {e}.",
    ),
    (
        "The model no longer sees the messages above: they do not fit its context.",
        "Модель більше не бачить повідомлень вище: вони не вміщуються в її контекст.",
    ),
    (
        "The model reads these before every message: a role, a language, how long to answer. They take part of the context. Leave empty for none.",
        "Модель читає їх перед кожним повідомленням: роль, мова, довжина відповіді. Вони займають частину контексту. Якщо не потрібні, залиште поле порожнім.",
    ),
    (
        "The model was downloaded but could not be added to the list: {error}.",
        "Модель завантажено, але не додано до списку: {error}.",
    ),
    (
        "The model was taken off the list, but its file could not be deleted ({e}). Delete it in File Explorer: {path}",
        "Модель прибрано зі списку, але її файл не вдалося видалити ({e}). Видаліть його у Провіднику: {path}",
    ),
    (
        "The model's context of {context} tokens has no room for the rest of this reply. Choose a longer context in Settings > Models.",
        "У контексті моделі, {context} токенів, немає місця для продовження цієї відповіді. Виберіть довший контекст у розділі Налаштування > Моделі.",
    ),
    (
        "The model's settings could not be saved: {error}.",
        "Не вдалося зберегти налаштування моделі: {error}.",
    ),
    (
        "The name could not be saved: {error}.",
        "Не вдалося зберегти назву: {error}.",
    ),
    (
        "The new version is installed but could not be started ({e}). Close Litebrisk LLM and start it again.",
        "Нову версію встановлено, але вона не запустилася ({e}). Закрийте Litebrisk LLM і запустіть її знову.",
    ),
    (
        "The old llama.cpp could not be deleted: {error}.",
        "Не вдалося видалити стару llama.cpp: {error}.",
    ),
    (
        "The one the last chat used",
        "Та, що була в останньому чаті",
    ),
    (
        "The other answer could not be shown: {error}.",
        "Не вдалося показати іншу відповідь: {error}.",
    ),
    (
        "The partial download could not be deleted: {error}.",
        "Не вдалося видалити незавершене завантаження: {error}.",
    ),
    ("The pasted image", "Вставлене зображення"),
    (
        "The port must be a number from {LOWEST_PORT} to 65535.",
        "Порт має бути числом від {LOWEST_PORT} до 65535.",
    ),
    (
        "The project could not be created: {error}.",
        "Не вдалося створити проєкт: {error}.",
    ),
    (
        "The project could not be deleted: {error}.",
        "Не вдалося видалити проєкт: {error}.",
    ),
    (
        "The project could not be renamed: {error}.",
        "Не вдалося перейменувати проєкт: {error}.",
    ),
    (
        "The projects could not be read: {error}.",
        "Не вдалося прочитати проєкти: {error}.",
    ),
    (
        "The prompt was not saved: it is longer than {limit}.",
        "Заготовку не збережено: вона довша за {limit}.",
    ),
    (
        "The prompt was not saved: {error}.",
        "Заготовку не збережено: {error}.",
    ),
    (
        "The remote servers could not be read: {error}.",
        "Не вдалося прочитати список віддалених серверів: {error}.",
    ),
    (
        "The reply could not be saved",
        "Не вдалося зберегти відповідь",
    ),
    (
        "The reply could not be saved: {error}.",
        "Не вдалося зберегти відповідь: {error}.",
    ),
    ("The reply is ready.", "Відповідь готова."),
    (
        "The reply stopped at the model's context limit of {context} tokens. Continue makes room by leaving out the oldest messages. A longer context is in Settings > Models.",
        "Відповідь дійшла до межі контексту моделі, {context} токенів. Кнопка «Продовжити» звільнить місце: найстаріших повідомлень модель більше не побачить. Довший контекст вибирається в розділі Налаштування > Моделі.",
    ),
    (
        "The reply stopped at the model's context limit of {context} tokens. Start a new chat, or choose a longer context in Settings > Models.",
        "Відповідь дійшла до межі контексту моделі, {context} токенів. Почніть новий чат або виберіть довший контекст у розділі Налаштування > Моделі.",
    ),
    (
        "The reply stopped before its end.",
        "Відповідь перервалася, не дійшовши до кінця.",
    ),
    (
        "The saved Hugging Face token is not one; add it again.",
        "Збережений токен Hugging Face не схожий на токен; додайте його знову.",
    ),
    (
        "The saved prompts could not be read: {error}.",
        "Не вдалося прочитати заготовки: {error}.",
    ),
    (
        "The server could not be removed: {error}.",
        "Не вдалося прибрати сервер: {error}.",
    ),
    (
        "The server has no model list at this address. OpenAI-compatible addresses usually end in /v1.",
        "За цією адресою в сервера немає списку моделей. Адреси API як в OpenAI зазвичай закінчуються на /v1.",
    ),
    (
        "The server lists no models now; the list was kept.",
        "Зараз сервер не показує жодної моделі; попередній список збережено.",
    ),
    (
        "The server lists no models.",
        "Сервер не показує жодної моделі.",
    ),
    (
        "The server refused the key. Check that it was copied whole.",
        "Сервер не прийняв ключ. Перевірте, що його скопійовано повністю.",
    ),
    (
        "The server refused the key. Enter a working one in Settings > Remote servers.",
        "Сервер не прийняв ключ. Введіть робочий у розділі Налаштування > Віддалені сервери.",
    ),
    (
        "The server stopped the reply at its length limit. Start a new chat, or ask for a shorter answer.",
        "Сервер зупинив відповідь на своїй межі довжини. Почніть новий чат або попросіть відповісти коротше.",
    ),
    (
        "The server was not saved: {e}.",
        "Сервер не збережено: {e}.",
    ),
    (
        "The server was removed, but Credential Manager did not delete its key ({error}). Remove \"{name}\" there.",
        "Сервер прибрано, але диспетчер облікових даних не видалив його ключ ({error}). Видаліть там «{name}».",
    ),
    (
        "The server's key could not be read from Credential Manager ({error}).",
        "Не вдалося прочитати ключ сервера з диспетчера облікових даних ({error}).",
    ),
    (
        "The server's key in Credential Manager is not text. Enter it again in Settings > Remote servers.",
        "Ключ сервера в диспетчері облікових даних не є текстом. Введіть його знову в розділі Налаштування > Віддалені сервери.",
    ),
    (
        "The server's key is missing from Credential Manager. Enter it again in Settings > Remote servers.",
        "У диспетчері облікових даних немає ключа сервера. Введіть його знову в розділі Налаштування > Віддалені сервери.",
    ),
    (
        "The server's models could not be listed: {error}.",
        "Не вдалося отримати список моделей сервера: {error}.",
    ),
    (
        "The star could not be saved: {error}.",
        "Не вдалося зберегти позначку: {error}.",
    ),
    (
        "The title could not be saved: {error}.",
        "Не вдалося зберегти назву: {error}.",
    ),
    (
        "The token could not be checked: {error}.",
        "Не вдалося перевірити токен: {error}.",
    ),
    (
        "The token could not be saved in Credential Manager ({error}).",
        "Не вдалося зберегти токен у диспетчері облікових даних ({error}).",
    ),
    (
        "The token is no longer used, but Credential Manager did not delete it ({error}). It is listed there as “{TOKEN_TARGET}”.",
        "Токен більше не використовується, але диспетчер облікових даних не видалив його ({error}). Там він називається «{TOKEN_TARGET}».",
    ),
    (
        "The update could not be verified ({error}), so it was not installed.",
        "Не вдалося перевірити справжність оновлення ({error}), тому його не встановлено.",
    ),
    (
        "The update failed: {error}. Nothing was changed; try again later.",
        "Оновлення не вдалося: {error}. Нічого не змінилося; спробуйте пізніше.",
    ),
    ("Theme", "Тема"),
    (
        "There are no models on this computer. Download one to go on with this chat.",
        "На цьому комп’ютері немає моделей. Завантажте будь-яку, щоб продовжити цей чат.",
    ),
    ("Thinking", "Роздуми"),
    (
        "Thinking… {n} words",
        "Думає… {n} слово|Думає… {n} слова|Думає… {n} слів",
    ),
    (
        "This computer has a graphics card, but the installed runtime is for the processor only.",
        "На цьому комп’ютері є відеокарта, але встановлена llama.cpp розрахована лише на процесор.",
    ),
    (
        "This computer's memory could not be read.",
        "Не вдалося дізнатися, скільки пам’яті в цього комп’ютера.",
    ),
    (
        "This copy was not installed by the setup, so it cannot update itself. Download the new version from the release page.",
        "Цю копію поставлено без програми встановлення, тому вона не може оновити себе сама. Завантажте нову версію зі сторінки випуску.",
    ),
    (
        "This folder is set by the LITEBRISK_LLM_DATA variable or by a portable copy, so it moves with them, not from here.",
        "Цю папку задано змінною LITEBRISK_LLM_DATA або переносною копією, тому вона переноситься разом із ними, а не звідси.",
    ),
    (
        "This is Litebrisk LLM {version}.",
        "Це Litebrisk LLM {version}.",
    ),
    (
        "This is everything the report includes. Open on GitHub shows it in an issue you can edit; nothing is sent until you submit it there, which needs a GitHub account.",
        "Це все, що ввійде у звернення. «Відкрити на GitHub» покаже його у формі, яку можна змінити; нічого не надішлеться, доки ви не надішлете його там, а для цього потрібен обліковий запис GitHub.",
    ),
    ("This list", "Цей список"),
    (
        "This message takes {tokens} tokens, and the model's context of {context} has room for {room} beside the reply.",
        "Повідомлення займає {tokens} токенів, а в контексті моделі на {context} є місце для {room}, не рахуючи відповіді.",
    ),
    (
        "This model needs a Hugging Face account and its author's approval. Add a token in Settings > Network to download it.",
        "Для цієї моделі потрібні обліковий запис Hugging Face і згода автора. Щоб завантажити її, додайте токен у розділі Налаштування > Мережа.",
    ),
    (
        "This reply is in another version of the chat, which cannot be shown while a reply is being written or a message is edited.",
        "Ця відповідь в іншій версії чату. Її не можна показати, поки пишеться відповідь або редагується повідомлення.",
    ),
    (
        "This repository has no GGUF models the app can download.",
        "У цьому репозиторії немає моделей GGUF, які програма може завантажити.",
    ),
    (
        "This version of llama.cpp cannot run {kind} models yet. A later version of Litebrisk LLM may.",
        "Ця версія llama.cpp поки не вміє запускати моделі {kind}. Можливо, зможе одна з наступних версій Litebrisk LLM.",
    ),
    (
        "Thought for {n} words",
        "Роздуми: {n} слово|Роздуми: {n} слова|Роздуми: {n} слів",
    ),
    ("To the end", "До кінця"),
    ("To {folder}", "У {folder}"),
    ("Today", "Сьогодні"),
    (
        "Too large even with part of it on the processor.",
        "Завелика, навіть якщо частина працює на процесорі.",
    ),
    (
        "Too large for this computer",
        "Завелика для цього комп’ютера",
    ),
    ("Total", "Усього"),
    ("Trending", "Зараз популярні"),
    ("Try again", "Спробувати знову"),
    ("Turn CUDA off", "Вимкнути CUDA"),
    ("Turn on the local API", "Увімкнути локальний API"),
    ("Uncensored", "Без цензури"),
    ("Undo", "Повернути"),
    ("Undo typing", "Скасувати введення"),
    ("Unfinished downloads", "Незавершені завантаження"),
    ("Unpacking llama.cpp…", "Розпаковуємо llama.cpp…"),
    ("Unpin", "Відкріпити"),
    ("Unpin chat", "Відкріпити чат"),
    ("Up to 4B", "До 4B"),
    (
        "Up to {MAX_LABEL} characters; empty for its own name",
        "До {MAX_LABEL} знаків; порожнє поле поверне власну назву",
    ),
    ("Update", "Оновити"),
    ("Updates", "Оновлення"),
    (
        "Use CUDA on the NVIDIA card (experimental)",
        "Використовувати CUDA на карті NVIDIA (експериментально)",
    ),
    ("Use a 4K context", "Узяти контекст 4K"),
    ("Use a {context} context", "Взяти контекст {context}"),
    (
        "Use https, or plain http to an IP address on your own network. Keys are kept in Windows Credential Manager and sent only to their server. Work offline stops all of it.",
        "Підійде адреса https або звичайний http з IP-адресою у вашій мережі. Ключі зберігаються в диспетчері облікових даних Windows і надсилаються лише своєму серверу. Робота без інтернету вимикає все це.",
    ),
    ("Use the app's settings", "Узяти налаштування програми"),
    (
        "Use {way}: it writes faster here",
        "Перемкнути на варіант «{way}»: тут він пише швидше",
    ),
    ("Waiting for the server…", "Чекаємо на сервер…"),
    (
        "Waits for {n} downloads",
        "Чекає на {n} завантаження|Чекає на {n} завантаження|Чекає на {n} завантажень",
    ),
    ("Weights", "Ваги"),
    ("What can I help with?", "Чим допомогти?"),
    (
        "When you go back to a long chat, the model reads it from here in seconds instead of reading the whole conversation again. Kept for chats over {tokens} tokens, at most {size} in all; the oldest go first. Clearing only makes those chats slower to answer the first time.",
        "Коли ви повертаєтеся до довгого чату, модель за секунди бере його звідси, а не читає заново. Зберігаються чати, довші за {tokens} токенів, загалом не більше {size}; найстаріші видаляються першими. Якщо все видалити, ці чати лише один раз відповідатимуть повільніше.",
    ),
    (
        "Whether a file fits is known once llama.cpp is installed. It comes with the first model you download.",
        "Чи вміститься файл, стане відомо, коли встановиться llama.cpp. Вона завантажиться разом із першою моделлю.",
    ),
    ("Which model should answer?", "Яка модель відповідатиме?"),
    (
        "While you work in other programs",
        "Коли ви в інших програмах",
    ),
    ("Will it fit?", "Чи вміститься?"),
    (
        "Windows could not ask where to save: {error}.",
        "Windows не змогла запитати, куди зберегти: {error}.",
    ),
    ("Work offline", "Робота без інтернету"),
    ("Work offline is on", "Увімкнено роботу без інтернету"),
    (
        "Work offline is on (Settings > Network).",
        "Увімкнено роботу без інтернету (Налаштування > Мережа).",
    ),
    (
        "Work offline is on, so nothing is sent to the server. Turn it off in Settings > Network to use remote models.",
        "Увімкнено роботу без інтернету, тому серверу нічого не надсилається. Щоб користуватися моделями на серверах, вимкніть її в розділі Налаштування > Мережа.",
    ),
    (
        "Work offline is on, so the token cannot be checked. Turn it off above first.",
        "Увімкнено роботу без інтернету, тому перевірити токен не можна. Спочатку вимкніть її вище.",
    ),
    (
        "Work offline is on, so updates cannot be checked.",
        "Увімкнено роботу без інтернету, тому перевірити оновлення не можна.",
    ),
    (
        "Work offline is on. Turn it off in Settings > Network to search Hugging Face.",
        "Увімкнено роботу без інтернету. Щоб шукати на Hugging Face, вимкніть її в розділі Налаштування > Мережа.",
    ),
    (
        "Works in every program while Litebrisk LLM is running.",
        "Працює в будь-якій програмі, поки запущено Litebrisk LLM.",
    ),
    (
        "Writes faster with {helper}",
        "Швидше пише з помічником {helper}",
    ),
    (
        "Writing three short replies",
        "Пишемо три короткі відповіді",
    ),
    (
        "Written at {tps} tokens (word parts) a second",
        "Швидкість відповіді: {tps} токенів (частин слів) за секунду",
    ),
    ("Wrong memory estimate", "Хибна оцінка пам’яті"),
    ("Yesterday", "Учора"),
    ("You", "Ви"),
    ("You have the latest version.", "У вас остання версія."),
    ("You moved the folder here.", "Ви перенесли папку сюди."),
    ("[image: {name}]", "[зображення: {name}]"),
    (
        "a key could not be made ({e})",
        "не вдалося створити ключ ({e})",
    ),
    ("another model", "інша модель"),
    (
        "as good as the original, the slowest and largest",
        "не гірше за оригінал, найповільніше й найбільше",
    ),
    ("by {author}", "автор: {author}"),
    ("card", "відеокарта"),
    ("card with helper", "відеокарта з помічником"),
    (
        "closer to the original, slower and larger",
        "ближче до оригіналу, але повільніше й більше",
    ),
    ("high thinking", "думає багато"),
    (
        "llama.cpp could not load this model's image support, so it reads text only. Edit the message and remove the images, or choose another model.",
        "llama.cpp не змогла завантажити підтримку зображень цієї моделі, тому вона читає лише текст. Змініть повідомлення і приберіть зображення або виберіть іншу модель.",
    ),
    (
        "llama.cpp is being installed. Wait for it to finish first.",
        "Встановлюється llama.cpp. Спочатку дочекайтеся кінця.",
    ),
    (
        "llama.cpp is not installed yet.",
        "llama.cpp ще не встановлено.",
    ),
    (
        "llama.cpp stopped before it could answer.",
        "llama.cpp зупинилася, не встигнувши відповісти.",
    ),
    (
        "llama.cpp stopped unexpectedly (exit code {code}). Your next message starts it again.",
        "llama.cpp несподівано зупинилася (код завершення {code}). Наступне повідомлення запустить її знову.",
    ),
    (
        "llama.cpp stopped while loading the model.",
        "llama.cpp зупинилася під час завантаження моделі.",
    ),
    (
        "llama.cpp's last log lines are included, with file paths and your user name taken out.",
        "Додано останні рядки журналу llama.cpp, без шляхів до файлів і вашого імені користувача.",
    ),
    ("low thinking", "думає мало"),
    ("medium thinking", "думає середньо"),
    (
        "much smaller than the original and almost as good",
        "набагато менше за оригінал і майже не гірше",
    ),
    ("no helper", "без помічника"),
    ("no key", "без ключа"),
    ("no thinking", "не думає"),
    ("not chat models: {count}", "не для чату: {count}"),
    ("not included: {names}", "не включено: {names}"),
    (
        "not supported by llama.cpp: {count}",
        "не підтримуються llama.cpp: {count}",
    ),
    ("processor", "процесор"),
    ("processor with helper", "процесор із помічником"),
    (
        "takes the least memory, but answers are noticeably worse",
        "займає найменше пам’яті, але відповідає помітно гірше",
    ),
    (
        "the graphics card could not load it, so it ran on the processor.",
        "відеокарта не змогла її завантажити, тому вона працювала на процесорі.",
    ),
    (
        "the helper could not be loaded with it.",
        "помічник не завантажився разом із нею.",
    ),
    (
        "the key could not be read from Credential Manager ({e})",
        "не вдалося прочитати ключ із диспетчера облікових даних ({e})",
    ),
    (
        "the key could not be saved in Credential Manager ({e})",
        "не вдалося зберегти ключ у диспетчері облікових даних ({e})",
    ),
    (
        "the measurement failed: {e}.",
        "вимірювання не вдалося: {e}.",
    ),
    ("the model", "модель"),
    ("the model was unloaded.", "модель вивантажили."),
    ("this kind of", "такого виду"),
    ("today", "сьогодні"),
    ("too large: {count}", "завеликі: {count}"),
    ("unknown", "невідомий"),
    ("updated {when}", "оновлено {when}"),
    (
        "which shares this computer's memory",
        "зі спільною пам’яттю комп’ютера",
    ),
    ("with a key", "з ключем"),
    ("with memory of its own", "з власною пам’яттю"),
    (
        "without files to download: {count}",
        "без файлів для завантаження: {count}",
    ),
    ("{at} of {total}", "{at} з {total}"),
    ("{card} on the graphics card", "{card} на відеокарті"),
    (
        "{card} on the graphics card and {memory} of memory",
        "{card} на відеокарті та {memory} пам’яті",
    ),
    ("{context} context", "контекст {context}"),
    ("{context}-token context", "контекст {context} токенів"),
    ("{count} downloads", "завантажень: {count}"),
    ("{count} likes", "вподобань: {count}"),
    ("{count} tokens", "токенів: {count}"),
    ("{done} of {total}", "{done} з {total}"),
    (
        "{drive} has {free} free; the folder needs {needed}.",
        "На диску з папкою {drive} вільно {free}, а потрібно {needed}.",
    ),
    (
        "{error} Try again, or check the network.",
        "{error} Спробуйте знову або перевірте мережу.",
    ),
    (
        "{error}. Try New key.",
        "{error}. Спробуйте кнопку «Новий ключ».",
    ),
    ("{gb} GB", "{gb} ГБ"),
    (
        "{keys} could not be turned on: {error}.",
        "Не вдалося ввімкнути {keys}: {error}.",
    ),
    ("{license} license", "ліцензія {license}"),
    (
        "{license} · {downloads} downloads in the last month · {files} versions",
        "{license} · завантажень за місяць: {downloads} · версій: {files}",
    ),
    ("{memory} of memory", "{memory} пам’яті"),
    (
        "{models}, {size} downloaded",
        "{models}, завантажено {size}",
    ),
    ("{model} on {host}", "{model} на {host}"),
    (
        "{model} runs on this computer. Nothing you type here leaves it.",
        "{model} працює на цьому комп’ютері. Усе, що ви тут пишете, залишається на ньому.",
    ),
    (
        "{model} runs on {server}. What you type here is sent to {host}.",
        "{model} працює на {server}. Те, що ви тут пишете, надсилається на {host}.",
    ),
    (
        "{name} ({size}) can help this model write faster: it guesses the next words and this model checks them.",
        "З {name} ({size}) ця модель може писати швидше: помічник вгадує наступні слова, а вона їх перевіряє.",
    ),
    (
        "{name} could help it write faster, but there is not enough memory for both at this context.{dropped}",
        "{name} могла б пришвидшити її, але для обох за такого контексту бракує пам’яті.{dropped}",
    ),
    (
        "{name} could not be loaded (exit code {code}). The file may be damaged, or the model may need more memory than is free.",
        "Не вдалося завантажити {name} (код завершення {code}). Можливо, файл пошкоджено або моделі потрібно більше пам’яті, ніж вільно.",
    ),
    (
        "{name} does not fit in the memory that is free now. Close other programs, or pick a smaller file of this model in Discover.",
        "{name} не вміщується у вільну зараз пам’ять. Закрийте інші програми або виберіть у каталозі менший файл цієї моделі.",
    ),
    (
        "{name} does not read images. Choose a model marked Reads images in My models.",
        "{name} не читає зображень. Виберіть у розділі «Мої моделі» модель із позначкою «Читає зображення».",
    ),
    (
        "{name} guesses the next words and this model checks them: the same answers, written faster. It adds {size} to the memory above.{dropped}",
        "{name} вгадує наступні слова, а ця модель їх перевіряє: відповіді ті самі, але пишуться швидше. До пам’яті вище додається {size}.{dropped}",
    ),
    (
        "{name} helps it write faster.{dropped}",
        "{name} допомагає їй писати швидше.{dropped}",
    ),
    ("{name} is already in the list.", "{name} уже в списку."),
    ("{name} is answering", "{name} відповідає"),
    (
        "{name} is answering the local API",
        "{name} відповідає локальному API",
    ),
    (
        "{name} ran out of memory with a {context} context. A shorter context needs less; closing other programs frees more.",
        "{name} забракло пам’яті з контекстом {context}. Коротшому контексту потрібно менше; ще пам’ять звільниться, якщо закрити інші програми.",
    ),
    ("{name} ready", "{name} готова"),
    (
        "{name} was not attached: it could not be read in {seconds} seconds.",
        "{name}: не вдалося додати. Його не вдалося прочитати за {seconds} секунд.",
    ),
    (
        "{name} was not attached: it has a password. Save a copy without one.",
        "{name}: не вдалося додати. Він захищений паролем. Збережіть копію без пароля.",
    ),
    (
        "{name} was not attached: it has more than {limit} MB of text.",
        "{name}: не вдалося додати. У ньому більше {limit} МБ тексту.",
    ),
    (
        "{name} was not attached: it is an old Office file or has a password. Save it as .docx without a password.",
        "{name}: не вдалося додати. Це старий файл Office або файл з паролем. Збережіть його як .docx без пароля.",
    ),
    (
        "{name} was not attached: it is damaged or cannot be read.",
        "{name}: не вдалося додати. Він пошкоджений або не читається.",
    ),
    (
        "{name} was not attached: it is larger than {limit} MB.",
        "{name}: не вдалося додати. Він більший за {limit} МБ.",
    ),
    (
        "{name} was not attached: its pages are pictures, with no text in them.",
        "{name}: не вдалося додати. Його сторінки — картинки, тексту в них немає.",
    ),
    (
        "{name} was not attached: only text, PDF and Word (.docx) files can be read. An old text file may have to be saved as UTF-8 first.",
        "{name}: не вдалося додати. Читаються лише текст, PDF і Word (.docx). Старий текстовий файл, можливо, треба спершу зберегти в UTF-8.",
    ),
    (
        "{name} was not attached: there is no text in it.",
        "{name}: не вдалося додати. У ньому немає тексту.",
    ),
    (
        "{name} was not attached: {error}.",
        "{name}: не вдалося додати. {error}.",
    ),
    ("{name} · sent to {host}", "{name} · надсилається на {host}"),
    (
        "{name}'s file is damaged or incomplete, so llama.cpp cannot read it. Delete it and download it again, or import a whole copy.",
        "Файл моделі {name} пошкоджений або неповний, тому llama.cpp не може його прочитати. Видаліть її та завантажте заново або додайте цілу копію.",
    ),
    (
        "{name}: {missing} of {pages} pages are pictures, so the model will not see what they say.",
        "{name}: сторінок-картинок {missing} з {pages}, що на них написано, модель не побачить.",
    ),
    ("{n} bytes", "{n} байт|{n} байти|{n} байтів"),
    (
        "{n} chats deleted",
        "{n} чат видалено|{n} чати видалено|{n} чатів видалено",
    ),
    (
        "{n} chats selected",
        "Вибрано {n} чат|Вибрано {n} чати|Вибрано {n} чатів",
    ),
    ("{n} days ago", "{n} день тому|{n} дні тому|{n} днів тому"),
    (
        "{n} downloads stopped",
        "{n} завантаження зупинено|{n} завантаження зупинено|{n} завантажень зупинено",
    ),
    ("{n} files", "{n} файл|{n} файли|{n} файлів"),
    (
        "{n} images, not included",
        "{n} зображення, не увійшло у файл|{n} зображення, не увійшли у файл|{n} зображень, не увійшли у файл",
    ),
    (
        "{n} larger models need more memory than this computer can give them.",
        "Ще {n} моделі потрібно більше пам’яті, ніж має цей комп’ютер.|Ще {n} моделям потрібно більше пам’яті, ніж має цей комп’ютер.|Ще {n} моделям потрібно більше пам’яті, ніж має цей комп’ютер.",
    ),
    ("{n} models", "{n} модель|{n} моделі|{n} моделей"),
    (
        "{n} months ago",
        "{n} місяць тому|{n} місяці тому|{n} місяців тому",
    ),
    (
        "{n} more uploads of this model",
        "Ще {n} варіант цієї моделі|Ще {n} варіанти цієї моделі|Ще {n} варіантів цієї моделі",
    ),
    (
        "{n} more waiting",
        "ще {n} у черзі|ще {n} у черзі|ще {n} у черзі",
    ),
    ("{n} pages", "{n} сторінка|{n} сторінки|{n} сторінок"),
    ("{n} years ago", "{n} рік тому|{n} роки тому|{n} років тому"),
    (
        "{pool}, estimated: {parts}.\nFor a {context}-token context.",
        "{pool}, оцінка: {parts}.\nЗа контексту {context} токенів.",
    ),
    ("{size} of text", "{size} тексту"),
    ("{speed} tok/s measured", "виміряно {speed} ток/с"),
    (
        "{used} of {total} tokens. When it is full, the model no longer sees the oldest messages.",
        "{used} із {total} токенів. Коли пам’ять заповниться, модель перестане бачити найстаріші повідомлення.",
    ),
    (
        "{way}: writes {write} tok/s, reads {read} tok/s, first word after {seconds} s",
        "{way}: пише {write} ток/с, читає {read} ток/с, перше слово через {seconds} с",
    ),
    (
        "{when}, {version}: {speeds} tok/s",
        "{when}, {version}: {speeds} ток/с",
    ),
    (
        "{width} × {height} px. Click to open.",
        "{width} × {height} пікс. Натисніть, щоб відкрити.",
    ),
    ("× Will not fit", "× Не вміститься"),
    ("✓ Runs well", "✓ Працює добре"),
];
