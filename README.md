# Nimbus Island

By **Youssef Shosha**

Windows desktop companion and overlay built in **Rust**, combining a top-of-screen dynamic island, movable glass desktop clock, Dock, custom Launchpad, Control Center, local voice & AI commands, game telemetry, and live updates.

- **Installer**: `NimbusIsland-Setup.exe` ([Windows x64 installer](./NimbusIsland-Setup.exe) · [SHA-256](./NimbusIsland-Setup.exe.sha256))
- **Latest version**: `6.1.16`

---

## Install / التحميل

### English
1. Download `NimbusIsland-Setup.exe` and open it.
2. If Windows SmartScreen displays a blue window, click **More info**, then **Run anyway**.
3. The previous version is removed automatically and your settings are preserved.

- **Processor temperature**: shown while MSI Afterburner or Core Temp is running; otherwise CPU usage is displayed.
- **Weather**: select your city on the **Today** page.
- **Voice & AI (Optional)**: one-time downloads under **Settings > Voice**:
  - **Voice typing** (`592 MB`): voice typing and spoken commands.
  - **Understands everything** (`4.3 GB`): natural-language commands & Q&A (~4 GB free VRAM; pauses during games).
  - **Sees the screen** (`533 MB`): explain errors/images on screen (requires the model above; ~5 GB free VRAM while answering).
  - **Answers aloud** (`1.3 GB`): Egyptian Arabic & English TTS (~2.5 GB free VRAM).

### العربية
1. حمّل `NimbusIsland-Setup.exe` وافتحه.
2. لو ظهرت شاشة ويندوز الزرقاء، اضغط **More info** ثم **Run anyway**.
3. النسخة القديمة بتتشال تلقائياً وإعداداتك بتفضل محفوظة.

- **حرارة المعالج**: بتظهر لو MSI Afterburner أو Core Temp شغال؛ غير كده بتظهر نسبة شغل المعالج.
- **الطقس**: اختار مدينتك من صفحة **اليوم**.
- **الصوت والذكاء الاصطناعي (اختياري)**: تحميل مرة واحدة من **الإعدادات > الصوت**:
  - **الكتابة بالصوت** (`592 ميجا`): للكتابة بصوتك والأوامر الصوتية.
  - **يفهم أي كلام** (`4.3 جيجا`): لفهم الجمل الطبيعية والإجابة على الأسئلة (حوالي 4 جيجا VRAM فاضية؛ بيرتاح في الألعاب).
  - **ترى الشاشة** (`533 ميجا`): لشرح الأخطاء والصور على الشاشة (يحتاج اللي فوقه وحوالي 5 جيجا VRAM فاضية).
  - **يرد بصوت** (`1.3 جيجا`): للرد بصوت بالمصري والإنجليزي (حوالي 2.5 جيجا VRAM فاضية).

---

## Core Highlights / أبرز المزايا

- **Dynamic Island & Dock**: rotating telemetry (clock, weather, internet speed/usage, temps), running-apps drawer, tray icons manager, multi-window counts, and unread notification badges (1–9+).
- **Glass Desktop Clock & Control Center**: movable iOS-inspired glass clock that adapts to wallpaper brightness/colors with behind-mountain depth effect, plus floating glass Control Center (`Alt+C`) and 10 built-in wallpapers.
- **Custom Windows Key Launchpad**: compact glass panel rising from the Dock with Arabic/English search, app grid, power controls, and unread notifications panel while keeping Windows shortcuts (`Win+D`, `Win+E`, etc.) intact.
- **Emotional Cloud & DND**: weather-reactive cloud (sweating in heat, jacket in cold, umbrella in rain) with task check-ins & cooldowns, plus Do Not Disturb mode synced with focus timers.
- **Strict Game Mode**: hides cloud, popups, and extras immediately in fullscreen games, offers configurable FPS/1% low/CPU/GPU/RAM/VRAM telemetry, and logs post-game history.
- **Resting Screen (Moon)**: clean wallpaper, glass clock, volume controls (buttons/wheel/arrows), and live lyrics without locking the PC.
- **Local Voice & AI**: `Alt+X` commands, `Alt+W` voice typing, optional "Hey Nimbus" wake word, Arabic/English support, WhatsApp Web drafts, and in-app targeting.
- **Daily Utilities**: prayer times, Adhkar, quick notes, reminders, football live scores (18 leagues + match alerts), file shelf, downloads monitor, disk analyzer, and marked-text action bar.

---

## Release History / سجل الإصدارات

### 6.1.16
- **One glass page / صفحة زجاج واحدة**: the Island, Dock and Launchpad glass now share one page with tabs, quick profiles (Clear, Balanced, Deep), a switch to follow Windows transparency and a high contrast switch.
  - زجاج الجزيرة والدوك والقائمة في صفحة واحدة بتبويبات وملفات سريعة، مع احترام شفافية ويندوز ووضع التباين العالي.
- **Keyboard control / تحكم من الكيبورد**: Tab and Shift+Tab move the focus on the settings pages; Enter activates the focused item.
  - Tab و Shift+Tab للتنقل في الإعدادات وEnter للتشغيل.

### 6.1.15
- **Internal cleanup / تنضيف داخلي**: cleaner code for the Dynamic Island glass; nothing in the behaviour changes.
  - كود زجاج الديناميك ايلاند بقى أبسط، والسلوك زي ما هو.

### 6.1.14
- **Island real glass / زجاج الديناميك ايلاند**: the Dynamic Island itself is transparent real glass that shows the screen behind it, with soft refraction, and works with every look, also over fullscreen films. Turn it on or off, and pick its clarity and colour, under **Settings > Island > Island glass > Customize**.
  - الجزيرة نفسها بقت زجاج حقيقي شفاف بيورّي الشاشة اللي وراها، وبيشتغل مع كل المظاهر وفوق الفيديوهات في ملء الشاشة. شغّله أو اقفله واختار الوضوح واللون من **الإعدادات > الجزيرة > زجاج الجزيرة > تخصيص**.

### 6.1.13
- **Dock & Windows taskbar / الدوك وشريط ويندوز**: with **Keep Windows taskbar** on and taskbar auto-hide enabled, the Dock now stands above the taskbar's strip and no longer blocks it.
  - الدوك بقى يطفو فوق مكان شريط ويندوز المضبوط على الإخفاء التلقائي فمابقاش يغطيه.

### 6.1.12
- **Glass cursor / المؤشر الشفاف**: stays on over videos and fullscreen windows; turn off under **Settings > Desktop > Glide cursor**.
  - المؤشر الشفاف بقى شغال في الفيديوهات والشاشة الكاملة كمان.
- **Launchpad / قائمة زر ويندوز**: search ranks names that start with the query first; pinned apps first, then recent, then the rest, with a pin mark; right-click toggles pin.
  - البحث بيرتب اللي اسمه بيبدأ بكلمة البحث الأول، والمثبت على الدوك بيظهر الأول وعليه علامة، وكليك يمين يثبّت أو يشيل التثبيت.
- **Dock / الدوك**: right-click for **Run as administrator** (exe, bat, cmd), **Open file location**, **Close all windows**; faster window counts.
  - كليك يمين فيه تشغيل كمسؤول وفتح مكان الملف وإغلاق كل النوافذ.
- **Tray / أيقونات الخلفية**: refreshes every 0.5 s and shows the full name in a pill above the hovered icon.
- **Settings / الإعدادات**: type to filter rows (Arabic-aware); reset button beside Back restores the section (press twice); **Extras > Error log** writes `errors.log`.
  - بحث في الإعدادات واستعادة للقسم، وسجل أخطاء اختياري.
- **Glass / الزجاج**: separate clarity and colour for Dock and Launchpad under **Settings > Dock > Glass**.
- **Memory / الذاكرة**: voice, mind and speech engines rest sooner when idle.

### 6.1.11
- **Launchpad / قائمة زر ويندوز**:
  - Recently opened apps stand first (up to 12). Switch under **Settings > Extras > Launchpad recent apps**.
  - Arabic app names are found however the letters are written; **×** clears the search field.
  - البرامج اللي فتحتها آخر مرة تظهر الأول، والبحث بيلاقي الأسماء العربية بأي كتابة، و**×** بتمسح البحث.

### 6.1.10
- **Tray icons / أيقونات الخلفية**:
  - Click the arrow by the Dock clock or drag upwards. Left-click to restore the app window or invoke the default action; right-click to open the app's native Windows 11 tray menu (**Exit** / **Quit**).
  - Unresponsive apps: **Ctrl + left-click** → **End app** → **End now** within 5 seconds (save first; independent services may continue or restart).
  - في **الخلفية**: كليك شمال للاستعادة، كليك يمين لقائمة البرنامج الأصلية، و**Ctrl + كليك شمال** للإنهاء الإجباري خلال 5 ثوانٍ.

### 6.1.9
- **Background apps, windows & Dock**: drawer springs open on **Tray icons** (with **End app** / **End now** confirmation) and **Windows** (restore or close with **×**).
- **Add & arrange apps**: click **+** on the Dock to search or **Browse files…**; drag icons on the island's apps page to reorder.
- **Match alerts**: follow more than 12 fixtures with batched updates and automatic expiry when a match ends.
- Previews: `./tray-ar.png`, `./ar-picker.png`, `./tray-en.png`, `./en-picker.png`.

### 6.1.8
- **Running apps drawer**: open via upward drag from the Dock, the arrow by the clock, or right-click icon > **البرامج الشغّالة**.
- **Glass stability**: separate capture paths for Dock, island, and window motion with black-frame/flash checks and stale-size filtering.
- Preview: `./drawer-ar.png`.

### 6.1.7
- Glass responds to the desktop behind the island and settings even with motion disabled; glass density adapts to wallpaper brightness.
- Edge refraction on Dock and clock; per-button text color adaptation in Control Center; wallpaper passthrough on desktop widgets and rest controls.
- Installer and app share matching Windows version metadata.

### 6.1.5
- **Launchpad rises from the Dock**: centered above the Dock bar at the bottom of the screen instead of dropping under the island.

### 6.1.4
- **Launchpad in Dock glass**: real backdrop blur and edge refraction across the 780×470 panel, search field, app tiles, power buttons, and notifications panel.

### 6.1.3
- **Smaller Launchpad from the top**: compact 780×470 panel dropping below the island with app grid, search, power buttons, and notifications.

### 6.1.2
- **Winter snow**: removed from the Dock; falls inside the island on the Snow look only.

### 6.1.1
- **Dock counts & badges**: multi-window counts (top-right) and unread notification badges 1–9+ (bottom-right).
- **Custom Windows key Launchpad**: glass panel with Arabic/English search, power actions, and right-side unread notifications panel while preserving `Win+D`/`Win+E`.
- **Winter snow & Snow theme**: snowfall inside the island (25 FPS) with midnight-blue glass and frost/cyan accents.

### 5.5.0
- **Do not disturb**: via Control Center (Silent), Focus page, voice, or focus timer.
- **Emotional cloud**: reacts with sweat, jacket, and umbrella; checks in on unfinished tasks with cooldowns.
- **Strict game focus**: hides cloud, messages, and Control Center in fullscreen games.
- **Movable glass desktop clock**: drag when unlocked, adapts to wallpaper color, quarter-depth behind mountains, minute sweep light, plus 10 built-in wallpapers.
- **Control Center & Resting screen**: floating glass tiles (`Alt+C`), per-app volume/output controls, and moon rest mode with volume/arrow/wheel controls and live lyrics.

### 4.8.0
- Adhkar, quick notes, marked-text bar (translate, shorten, fix spelling), and optional local AI/voice stack.
- Modes, morning briefing, missed messages, file shelf, disk usage analyzer, slow-app detector, movable island, standalone Settings window, and in-app targeting.

### 4.5.0
- Dedicated command hotkey (`Alt+X`), optional "Hey Nimbus" wake word, multi-command parsing, stricter command matching, instant weather with nearest-airport correction, and smoother spring animations.

### 4.4.0
- Quick audio output switcher on Home, `Alt+W` voice commands/typing in Arabic & English, reminders, and RAM/VRAM readouts in GB.

### 4.3.0
- Animated face cloud greetings, closed-game history (duration, avg FPS, CPU, GPU, RAM), draggable game metric order, and auto-expanding lyrics.

### 4.2.0
- Dedicated Football tab (18 leagues, live scores, match-follow goal alerts), animated seconds on the open clock, and Extras toggle.

### 4.1.0
- Inline weather between clock and date, instant internet speed/usage on Home, focused Today page (prayers + tasks), calendar popup, no Spotify account required, and more lyrics.

### 4.0.0
- Rotating folded-island telemetry, Home lyrics toggle, configurable gaming HUD (up to 6 metrics + post-game summary), thin-line notifications over fullscreen video, global mic mute key, clipboard controls, 5-second page memory, active-video detection, and calmer UI.

---

## Attributions & Licenses / المصادر والتراخيص

- Football scores: **365Scores** (not affiliated; club crests belong to their respective clubs).
- Messaging integration: **WhatsApp Web** (not affiliated).
- Weather data: **Open-Meteo** and **Aviation Weather Center**.
- Optional local models: **Gemma 4** by Google (Apache 2.0); **VoiceTut** by Mohammed Aly (Apache 2.0), derived from **OmniVoice** (CC BY-NC 4.0, non-commercial use).