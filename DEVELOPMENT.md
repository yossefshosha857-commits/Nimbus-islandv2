# Working on Nimbus Island

The app is one small native Windows program written in Rust.

## Build and run

Install [Rust](https://rustup.rs). With the GNU toolchain, `windres` puts the icon and the file details into the exe; without it the program still builds, but has no icon.

Quit the running island, then run in this folder:

```powershell
cargo build --release
Copy-Item target\release\nimbus-island.exe NimbusIsland.exe
```

Double-click `NimbusIsland.exe` to start it. `NimbusIsland.exe --toggle` starts the island, or closes it when it is running; the desktop icon uses this.

Run `cargo test` for the automated checks. `cargo test live -- --ignored --nocapture` also asks the real lyrics service for a few songs, GitHub for the newest version, and a running Spotifast for its volume, which it sets to the same value again. `live_voice` fetches the files for voice typing if they are missing and writes down what is said in the sound files (16 kHz, mono, 16 bit) of the folder in `VOICE_SOUNDS`.

## Settings previews

Run the ignored `settings_previews` test separately with `NIMBUS_SHOTS` pointing to an existing output directory and `APPDATA` and `LOCALAPPDATA` pointing to an empty test profile. It draws all ten sections in both languages, checks control bounds and exports the Dock without opening windows. A null window handle in the test build skips background workers.

## Make the installer

Install [NSIS 3](https://nsis.sourceforge.io), then run:

```powershell
powershell -ExecutionPolicy Bypass -File tools\make-installer.ps1
```

This builds the program and writes `dist\NimbusIsland-Setup.exe`. The version comes from `Cargo.toml`; change it in `assets/app.rc` too.

The installer works for the current user only, in `%LOCALAPPDATA%\Programs\Nimbus Island` or the folder that the user chooses. Its window is drawn by the program itself: the setup file unpacks it, starts it with `--setup <setup file>`, and `src/setup.rs` starts the setup file again with `/S /D=<folder>`. The pages of NSIS are only shown if that window cannot be. The silent part closes a running island, writes the new files, and then deletes the old ones if they were in another folder (`DELETE_FILES` names each of them, so nothing else goes). `/S` alone installs without questions. A file that a new version no longer brings has to be added to `DELETE_FILES` and deleted after an update in the same folder.

To publish a version:

1. Create a release on GitHub and attach `NimbusIsland-Setup.exe`. Keep that file name, because the download link in the README uses it.
2. Write the whole number with its points in the tag, for example `v4.2.0`, or at least in the title. Installed islands compare it with their own number. A tag like `4` alone is not read as a version.
3. Do not mark the release as a draft or a pre-release.

Only the files of `dist\github-page` and the installer belong on GitHub, never `src`: with the source code anyone can build the same program under another name. The installer seals the program (`src/seal.rs`). That stops someone who edits the finished file, not someone who has the source code.

Installed islands tell their users within a day, but only once the release has an `.exe` file. The address of the project is `REPOSITORY` in `src/updates.rs`.

## Project layout

| File | Purpose |
| --- | --- |
| `src/main.rs` | Window and the message loop |
| `src/setup.rs` | The window of the installer |
| `src/app.rs` | State and behaviour: mouse, keyboard, pages, timer, notifications, game mode, animation timing |
| `src/settings.rs` | Everything the user can choose, and the file that keeps it |
| `src/ui.rs` | Drawing of the folded island, and what has to be drawn again |
| `src/pages.rs` | The pages of the open island, except for the next three |
| `src/day.rs` | The page for today: prayer times, tasks and the choice of a city. Paints the weather too |
| `src/scores.rs` | The football page: the matches, one match, the leagues, the matches that are followed and the message about a goal |
| `src/widgets.rs` | Parts that the pages share: tabs, cards, buttons, switches, sliders, icons |
| `src/language.rs` | English and Arabic: numbers, dates and how long ago something was |
| `src/theme.rs` | The looks and colours to choose from |
| `src/decor.rs` | What is painted on a look: stars, waves, trees, lanterns and so on |
| `src/shell.rs` | The body of the island: glass or paint, floating or attached to the edge, bent light, shadow |
| `src/glass.rs` | Takes and blurs the picture of the screen behind the glass |
| `src/gfx.rs` | GDI+ helpers, drawing surfaces and album art |
| `src/text.rs` | Sharp text with DirectWrite, Arabic direction, text cache |
| `src/player.rs` | The volume of the app that plays the music |
| `src/preview.rs` | Tells a video that the user has opened from one that YouTube plays under the mouse |
| `src/page.rs` | Reads which video is open in a browser, and presses its play button |
| `src/reach.rs` | What is done inside of an open window: the same tab, a chat by its name, whatever has a name on the screen |
| `src/sound.rs` | Listens to what the computer plays, and to the microphone |
| `src/sounds.rs` | The row on the Home page that chooses the speakers and the microphone |
| `src/talk.rs` | Voice typing as the island shows it: its key, the bars, the download |
| `src/orders.rs` | Understands what is said after "Hey Nimbus", and "remind me": words, numbers, times and names that sound alike. Text only |
| `src/mind.rs` | Understands what `orders.rs` does not, with a language model on this computer: its files, the question and the answer |
| `src/obey.rs` | Does it, and says so on the folded island |
| `src/ear.rs` | Notices the name of the island without a key, with the speech engine of Windows and offline |
| `src/people.rs` | The numbers of people to write to, encrypted for this user of Windows |
| `src/speech.rs` | Says the answers aloud: its files, the program that makes the voice, and numbers in Egyptian words |
| `src/voice.rs` | Voice typing itself: its files, the program that understands speech, and typing the words |
| `src/buddy.rs` | The little cloud: when it comes, what it says, and how it is painted |
| `src/hello.rs` | The word "hello" in handwriting, after every start of the computer and once for every new version |
| `src/startup.rs` | "Start with Windows": the task that starts the island when the user signs in |
| `src/missed.rs` | The rows that tell who has written while nobody was there |
| `src/history.rs` | The games that were played, and the file that keeps them |
| `src/today.rs` | Where the weather comes from, how prayer times are calculated, and the tasks |
| `src/control.rs` | The control centre: a window of its own with pieces of glass, their order, what each one does, and arranging them, and the bar at the top right of the screen |
| `src/rest.rs` | The resting screen behind the moon: the wallpaper, a large clock, the song with its words, and only the number of the volume for a moment after it changes. It is no lock |
| `src/bigclock.rs` | Its clock: tall digits of glass, worked out from lines, without a font |
| `src/desk.rs` | The same clock on the desktop, below all windows and behind the mountains of the wallpaper, where the user pulls it, the colour of its glass, and the wallpapers to choose from |
| `src/cards.rs` | The widgets on the desktop: pictures, weather, prayer, the tasks, the song, the computer, today's match and the quick note. They stand on the left side of the screen, above the wallpaper and below every window |
| `src/dock.rs` | The Dock at the bottom of the screen: the apps, their growth under the mouse, the bounce, the bin, the room it keeps in the work area of Windows, and the right click that opens its controls |
| `src/snip.rs` | Copy the text in a part of the screen: the frozen picture, the marked part and the reading by Windows |
| `src/screentime.rs` | How long each program sat in front, today and the days before, and the file that keeps it |
| `src/keys.rs` | The list of all shortcuts and spoken commands, and the search in it |
| `assets/wallpapers/` | These wallpapers, and small ones that are built into the program for the page |
| `src/football.rs` | Where the matches come from: the leagues, the questions, reading the answers, and finding what is new in a match |
| `src/crests.rs` | The crests of the teams: fetching them once and keeping them |
| `src/screen.rs` | The brightness of the screen |
| `src/sensors.rs` | Temperatures, and what goes through the network |
| `src/programs.rs` | The apps on the Apps page: what is installed, their icons, opening them, and the list of the user |
| `src/modes.rs` | Several commands with one name, and the file that keeps them |
| `src/morning.rs` | How the day looks, once a day or when someone asks |
| `src/jobs.rs` | What the language model does with a marked text and with a picture of the window in front |
| `src/downloads.rs` | What is being downloaded, told by the files in the Downloads folder |
| `src/disk.rs` | The largest folders and files, and their page |
| `src/busy.rs` | Which program takes the most of the processor |
| `src/adhkar.rs` | The adhkar and their times |
| `src/tour.rs` | The tips after the first start |
| `src/backup.rs` | The windows of Windows for the file with the settings |
| `src/clips.rs` | The clipboard, and the storage of copied texts, screenshots and files |
| `src/search.rs` | Finds words in the copies and the names of apps, Arabic ones however they are written |
| `src/lyrics.rs` | Finds the lyrics of a song on lrclib.net and reads their times |
| `src/updates.rs` | Asks GitHub for the newest version and compares the numbers |
| `src/web.rs` | Everything that is asked over the internet, and files that are fetched |
| `src/secure.rs` | Encryption by Windows, and SHA-256 |
| `src/shelf.rs` | Files that are pulled onto the island and out again |
| `src/seal.rs` | Notices when the finished program was changed |
| `src/workers.rs` | Background threads for everything that may take a moment |
| `src/system.rs` | Windows calls: media sessions, volume, notifications, game detection, PresentMon, startup |
| `build.rs`, `assets/app.rc` | Icon, author and version of the exe |
| `assets/bin/` | Bundled PresentMon 2.6.1 and its MIT licence, used for FPS |
| `tools/make-icon.ps1` | Draws the icon and the installer picture in `assets/` again |
| `tools/installer.nsi`, `tools/make-installer.ps1` | The installer |

## How it stays light

- The UI thread only draws and handles the mouse. Everything that can wait on another program runs in `workers.rs`, and media calls give up after 2.5 seconds.
- Each view is drawn once and kept. A frame copies that picture and adds the equalizer, so a full redraw only happens when something changes.
- There is no fixed timer. The app sleeps until the next thing is due: up to 240 frames per second, as many as the screen shows, while it opens or folds, 30 for the equalizer of the folded pill, and none while nothing changes.
- Glass takes at most 5 pictures a second while nothing changes behind it, 22 when something moves behind the folded island and 33 behind the open one. It draws again only when the picture differs. In games, in fullscreen and on the thin line no pictures are taken.
- While any app is fullscreen the folded island does not animate; the gaming HUD redraws only when its numbers change, at most about once a second, and does not follow the mouse.

## Behaviour worth knowing

- What has to show at once is told by Windows and not looked for: the volume, the microphone and the devices by Core Audio, drives by `WM_DEVICECHANGE`, the charger by `WM_POWERBROADCAST`, media by its events.
- Looks do not move unless the user wants it (`Settings::motion`). Then they are drawn 20 times a second; still ones cost nothing.
- The bars of the music listen to the speakers only while music plays and the bars can be seen, and only when `Settings::waves` is on. Otherwise their movement is made up.
- The rule for the program in front comes from `rules.txt`, then from "In browsers" or "In other apps". `browser_line=1` of versions before 3.6 is read as a line in browsers.
- The folded island takes turns with `App::turn_face`: `Face::Usual` for 12 seconds, then the network and the temperatures for 6 each. `sense_loop` in `workers.rs` measures only then, from 2.4 seconds before, and while the Home page is open. Its first answer comes after 0.2 seconds, so the page has its numbers when it appears. One look takes less than a millisecond; the drive is asked every eighth time because it answers slowly. `fold` in `ui.rs` gives all of them one width (`FACE_W` and what stands beside it), so the island does not change its shape while it turns. `App::is_wide` keeps that width also when nothing turns (`Settings::wide`).
- The shelf offers other programs only to copy, or they would delete their files after a drop. Pulling out runs `SHDoDragDrop` from the message loop (`shelf::carry`), because Windows keeps the thread busy until the button is up; a timer calls `App::tick` meanwhile. Explorer moves files after the drop has ended and does not tell it, so `App::tidy_shelf` looks a moment later which ones are still there. Windows lets no file through from Explorer while the island runs as administrator.
- The island is put above all other windows four times a second and whenever another window comes to the front. In a game once a second is enough.
- The temperature of the graphics card is the one Task Manager shows (`D3DKMTQueryAdapterInfo`), so it works for every maker. That of the processor needs a driver in the kernel. Such drivers are blocked by anti-cheat programs and by Windows, so none is bundled; `cpu_heat` only reads what MSI Afterburner or Core Temp share.
- A film is anything fullscreen that `is_excluded_foreground` knows not to be a game. `Settings::film` decides over it. Everything else that is fullscreen is left alone, with or without the numbers.
- `App::game` lives from the start of a game until its process has ended, also while another window is in front. The frame times of the whole game are kept as a histogram (`Frames` in `system.rs`).
- The page that was left is kept for `KEEP_PAGE`, or `KEEP_COPIES` after an entry was taken.
- Football comes from the service behind the website of 365Scores, which is not documented. `football.rs` only reads what it needs and leaves out what it does not understand. `cargo test real_ -- --ignored --nocapture` asks the real service. Nothing is asked while nobody looks at the page, except for the matches that are followed: one short question for all of them every 20 seconds while one is played, and nothing until 5 minutes before the first one begins. Only when goals have changed the match itself is asked for whoever scored; the name often comes later, so the message is shown at once and again with the name.
- Digits that roll (`widgets::rolling`) would draw the whole island 60 times a second. On the Home page the clock is therefore painted on top of the finished picture (`app.overlay.clock`), like the bars that follow the sound, and only the digits that change move.
- Prayer times follow the method that is usual in the country of the city. `today.rs` names them; its tests compare them with published times.
- Voice typing runs `whisper-server.exe` of whisper.cpp on a free port of this computer. It starts when someone speaks, ends after 8 minutes without a word, and Windows ends it when the island is gone (a job object). `voice.rs` names the exact files with their size and SHA-256, and nothing else is ever started. To use a newer one, change all of these together. `ggml-vulkan.dll` is taken from a release of llama.cpp, because whisper.cpp has none; it has to be made from the same version of ggml as the engine (`GGML_VERSION` in `ggml/CMakeLists.txt`, and `scripts/sync-llama.last` in the ggml repository names the commit).
- If the graphics card gives no answer, the same sound is given to the processor, and the card is not used again until the island restarts.
- The language is found by the model. When the answer is in neither Arabic nor English letters, the same sound is asked for once more in one of the two, because short sentences are often mistaken.
- An order begins with the name of the island (`orders::called`). The engine hears that name in many ways, so its consonants are compared (`orders::sounds`), as with the names of apps. Something that only sounds like it counts after a greeting, and is typed if no order follows. When the name was heard in Arabic, or the order is not understood, the same sound is asked for again with examples (`voice::ORDERS`) or in the other language. To add an order, add it to `Order`, to `understand` with a test in both languages, and to `App::obey`.
- `mind.rs` runs `llama-server.exe` with Gemma 4 E4B in the same way (`voice::Server`): a free port of this computer, a job object, exact files with size and SHA-256. `mind_loop` in `workers.rs` starts it when the key for commands goes down, and ends it after 5 minutes, in games (`App::watch_wake`) and when it is switched off. The rules come first, so clear orders never wait for it.
- The model can only write what `mind::grammar` allows: orders from `KNOWN`, or a few words. `mind::order` checks every one of them again, and if one is wrong none is done. To add an order, add it to `KNOWN`, to `mind::order` and to `RULES`. The JSON has to keep its usual spaces, or the answers get worse. The field `means` comes first because the model answers much better after it has said in English what is wanted.
- `speech.rs` runs `audiocpp_server.exe` with VoiceTut in the same way. `speech_loop` in `workers.rs` starts it when the key for commands goes down and says one word to itself, because the first sentence takes several seconds. Only the newest answer is said, and a new command ends the sound. The model reads Arabic digits as nonsense, so `aloud` writes them as Egyptian words. `live_speech` installs the files and writes what it says to `SPEECH_OUT`, without playing it.
- `live_mind` in `mind.rs` asks a running model the sentences of the tests and counts what is right (`MIND_PORT`, and `MIND_SET` for the other lists). Sentences that were used to make the rules better do not tell how good they are; write new ones for that.
- An answer that took too long or was stopped is dropped by its number (`App::thought_about`).
- What came before the island started is only read when the user has signed in less than 5 minutes ago (`system::just_on`), and only what is newer than that. For the first 30 seconds everything waits and is told together (`App::gathers`).
- Many players cannot repeat a song by themselves, Spotifast and browsers among them (`MediaInfo::repeats` is None). Then `App::watch_end` goes back to the start 0.8 seconds before the end.
- `Turns` in `system.rs` decides which app is shown when several have something. Windows names one of them; what the user turned to with the arrow stays until Windows names another one or something else begins. The loop in `workers.rs` pauses the others only after `Previews::judge` has let a film through, so a preview under the mouse stops no song. `App::rolled` keeps the old cover and names while the card turns.
- The widgets (`cards.rs`) are a window of their own above the desktop. They stand on the left of the primary screen, `MARGIN` from its edge, and ask for the matches only while they are seen on the wallpaper (`wants_matches`). The right side is free for the island and the bar.
- In replacement mode the Dock (`dock.rs`) takes the place of the taskbar and registers as an appbar, so Windows keeps room for it at the bottom and maximised windows end above it. The taskbar is switched to auto-hide once (the old state is kept in `taskbar.txt` and put back when the Dock stops or the island ends) and hidden. While Start, search or a shell flyout is open (`system::shell_ui_open`) the taskbar stays and the Dock steps aside, so Windows' own menus open. A right click opens the Dock section. Floating mode skips appbar registration and leaves the Windows taskbar alone. The cloud opens Home. Moving a pin on the Dock changes the saved Apps order. `Does::Dock` in `orders.rs` opens and closes it by voice. While the taskbar is away `system.rs` keeps `taskbar.txt` in `%APPDATA%\NimbusIsland`; `system::return_taskbar` reads it at the next start after a forced end and shows the taskbar again.
- Copying text from the screen is `Key::COPY` (`Alt+T`). `App::update_copy_key` asks Windows for it while it is switched on and no game is in front, and gives it back when it is off or a game begins; `retry_copy_key` asks again when another program had it.
- The list of shortcuts (`keys.rs`) is built from the keys of the settings, a few sentences that have an order of their own, and every `Act` of `orders::catalogue()`. Its search uses `search::find`, so Arabic letters that people mix up are found too.
- The examples in `voice::ORDERS` come back as an answer when the engine did not hear well. So a second answer only counts if it sounds like the first (`orders::difference`), and it may not change what is to be done when the first one was clear.
- What is done with keys or with the window in front is a line in `orders::ACTS`, with all the ways to say it. Nothing else may be said with it, so that a sentence does not press keys by accident.
- The weather of the model is corrected by the nearest airport (`today::weather`). The last answers are kept in `weather.txt` and shown at the start.
- An app is opened by its name (`orders::fits`, 0 to 100): `SURE` is enough by itself, `LIKELY` only after the list of what is installed was read again. Websites in `SITES` come after the apps.
- A reminder is a task with a time, `0@<milliseconds since 1970>` in `tasks.txt`. Versions before 4.4 show it as a task without a time.
- Windows has no documented way to choose the speakers. `use_sound_device` uses `IPolicyConfig`, like the sound settings and every other switcher. FxSound sets itself as the device again after each change and plays into the one that was chosen; it notes that one in the registry, and `behind_fxsound` shows it. `cargo test live_output -- --ignored --nocapture` lists the devices and chooses the used ones again, which changes nothing.
- `Alt+W` is a hotkey of Windows too. While it is held, the letter alone is kept from other programs, so that whoever lets go of Alt first does not write a W. The words are typed with `SendInput`, so the clipboard is not touched.
- `Panel::Calendar` has no tab. It belongs to the one of the Home page (`Panel::tab`), and everything that goes through the pages uses `Panel::ALL`.
- Versions from 3.6 to 4.0 could connect an account of Spotify and kept it in `spotify.dat`. `App::new` deletes that file.
- `App::keep_game` puts a game into the list once its process has ended, another one begins, the island quits or Windows shuts down. While it runs, only sums are kept (`Loads` in `history.rs`), and nothing is written.
- The little cloud never interrupts: `App::is_free` has to say yes, and what it wants to say is dropped after 4 minutes. At the start "hello" is written instead (`buddy::begins_with`), only if Windows says that the user has signed in less than 5 minutes ago, and then how the day looks, once a day. It welcomes back after 15 minutes. Visits count minutes at the computer, 45 of them, and a break of 5 minutes starts them again. It is painted 22 times a second while it is there, and nothing of it runs otherwise.
- All lines of a song get the same width on the folded island (`lyric_width`), so it keeps still. Lines that are longer than `LYRIC_LIMIT` come in parts; `Lyrics::parts` guesses from their letters when each is sung.
- Gaming mode waits about 0.4 seconds before it starts and about 2 seconds after the game leaves fullscreen before it stops, so short switches do not flicker the HUD.
- The picture behind the glass comes from the Magnification API of Windows, with a magnifier window that is never shown. It can leave the island out, so the island does not see itself and still appears in screenshots and recordings. If it fails five times in a row, the glass stays plain and see-through.
- Settings of versions before 2.4 have no `gap` line. Looks then float and plain colours hang from the edge, as before.
- To add a look, describe it in `theme.rs`. Every group has 12, and its decoration is in `decor.rs`. The settings file stores its English name. A test checks that its text is readable over dark, bright and coloured windows.
- `glass.rs` and `shell.rs` use SSE2, so the program builds for 64-bit Intel and AMD (`x86_64`) only.
- PresentMon reads Windows ETW frame events, which Windows only allows for elevated processes. The app never asks for elevation by itself.
- A program that owns a `Progman` or `Shell_TrayWnd` window draws the desktop, so it is never a game and its desktop window does not count as fullscreen. This covers replacements for Explorer. Maximised windows with a title bar and tool windows are not games either.
- Lyrics use the position that the player reports. Times are only used when the recording has the same length (3 seconds). Results are kept in memory for the last 20 songs and never written to the disk. The service limits quick requests, so there is a short pause between them.
- The question for a new version is one request to `api.github.com`, a minute after the start and then every 24 hours, or after an hour when there was no answer. `told` in the settings file is the newest version that the island has shown, so it tells about each one once.
- YouTube starts a preview when the mouse rests on a picture, and the browser tells Windows its name as if it had been opened. `preview.rs` keeps the old song unless the title of the page is the name of the video, the user has clicked, or the last video of a list has ended. A preview with sound plays on when the mouse leaves the window, so that it goes on proves nothing before a minute has passed. A silent preview changes only the name: the length and `MediaInfo::told` stay those of the open video, so that one is still recognised when YouTube forgets to take the name back.
- Windows only hears about the video that played last. One that was opened after it and has not played is known from the title of the window (`preview::InFront`), and its address tells that it is a video and not a search. `page.rs` uses UI Automation for that. It stays outside of the page, because a browser that has to describe a whole page becomes slower. Only the play button looks inside.
- `reach.rs` reads the names in a whole page, but only when something was asked for. It never presses a button, and it types a message only after the chat beside the list has the right name. The list of chats is known by the highest field of the page, so the language of WhatsApp does not matter. `live_chat` tries it on a made-up page.
- `jobs.rs` treats a marked text and a picture as material that may come from anyone. The model gets no grammar of the orders there, so nothing in them can become a command. `Reach::read_marked` asks the window with UI Automation and presses `Ctrl+C` only when it does not tell, never in a console. The corrected text is pasted only if the same window is still in front. It is never typed, because a new line could send a message.
- The bar for a marked text comes after the mouse was pulled with its button down. `Reach::peek` only asks UI Automation: it presses nothing, copies nothing and keeps a hash, not the text. A click on the bar then goes the way of the spoken order.
- `busy.rs` looks at all processes every 10 seconds, on a thread of its own, and not at all during a game or when it is switched off.
- With its eyes (`--mmproj`) the model needs about 5 GB of the graphics card. So `work` in `workers.rs` ends the usual one, starts one with eyes for a single answer and ends it too. On the processor a picture takes 12 seconds instead of one and a half.
- A browser gives an unfinished file an ending of its own (`downloads::ENDS`). It counts as a download only after it has grown, and a new file goes to the shelf only if it was one of those or has the mark of the internet (`Zone.Identifier`). How large it will be is only known to the browser, and that is not read.
- `spot` in the settings is where the island was pulled to, in parts of 10000 of the screen from the middle of its top edge, so it fits another screen too. `caught` decides when it catches on. `App::offset` keeps every size of the island on the screen.
- Spotifast plays what it is told to (`play-search`). The first match for a singer is one song, so `play_singer` compares its singer with what was said and then asks for the artist. Spotify itself only opens `spotify:search:`.
- Voice typing hears Arabic twice on a graphics card: first to learn the language, then with examples of the spelling (`voice::SPELLING`). The same examples would spoil English. `voice::BY_EAR` corrects what is left; words that mean something with both letters do not belong there.
- A paused song keeps its place on the folded island for `KEEP_PAUSED`, with its colour. It does not move, so it costs nothing.
- The volume of the music is the one Windows keeps for every app, as in its volume mixer. `player.rs` looks for the sound whose program has the name that the media session gives, then for one that this program has started, and at last takes the only sound there is. Spotifast has a command for its own slider, so that one is used. The volume is looked up every 3 seconds while the Home page is open, and never in a game.
- The width stretches the folded island and, above 100%, the pages up to 520. The size enlarges everything. While a slider is pulled the best value is the one that brings its knob below the mouse, because the page moves with it; the settings are saved when it is released.
- Versions before 3.5 wrote `size=small`, `normal` or `large`. These are read as 90, 100 and 120.
- Memory is written by `sensors::part_of` as "10.2" and "/16 GB". The whole of the RAM is what is built in (`GetPhysicallyInstalledSystemMemory`), and that of the graphics card comes from the same question as its temperature. `games.json` keeps both in MB as `ram_used` and `ram_all`; version 4.3 wrote `ram` in percent, which is converted when it is read. `cargo test live_memory -- --ignored --nocapture` shows the numbers of this computer.
- GPU is the load of the busiest engine of the graphics card, the same number Task Manager shows.
- Windows tells only packaged apps about new notifications, so a background thread asks for the list once a second, and every 4 seconds during a game.
- Copies are read when Windows reports a change of the clipboard. Content marked with `ExcludeClipboardContentFromMonitorProcessing` or `CanIncludeInClipboardHistory` = 0 is not kept. Texts and file lists are encrypted with DPAPI.
- The clipboard test runs on a hidden desktop with its own clipboard, so it does not change yours.
- Settings are in `%APPDATA%\NimbusIsland`: `settings.txt`, `rules.txt`, `place.txt`, `tasks.txt`, `note.txt`, `matches.txt`, `games.json`, `apps.txt`, `weather.txt` and `people.bin`. Copies are in `%LOCALAPPDATA%\NimbusIsland\clips`. The uninstaller asks before it deletes them. It deletes `%LOCALAPPDATA%\NimbusIsland\voice` and `crests` without asking, because those can be downloaded again.
- Caps Lock and Num Lock are read together with the mouse position, at most 50 ms after a key was pressed. There is no keyboard hook, so the app only sees what is typed while its window has the keyboard.
- The shortcut is a hotkey of Windows (`RegisterHotKey`). It is given back while a game is in front. If another program has it, the app asks again every 5 seconds.
- The window never takes the keyboard by itself. The shortcut and the search field do that with `SetForegroundWindow`, and folding gives it back to the window that had it. While `App::stay` is set, the island does not fold when the mouse is elsewhere.
- The list of notifications (at most 60) is only in memory. A notification counts as missed during a game, a presentation or a film with "Silent" chosen, on the lock screen, and after 3 minutes without mouse or keyboard.
- What is installed comes from `shell:AppsFolder`, the start menu of Windows. Help files, websites and uninstallers are left out. It is read each time the list is opened.
- Explorer opens the apps, so they do not get administrator rights when the island has them. It would start an `.exe` in a folder of Windows, so the app makes a shortcut that also names the right folder and lets Explorer open that. The shortcuts are in `%APPDATA%\NimbusIsland\apps`, and the list of the user is in `apps.txt` next to that folder.
- A pinned copy has `-pinned` in its file name. Versions before 3.2 do not show such files.
- Every text stands next to its translation: `app.t("Today", "اليوم")`. Arabic pages are not laid out separately: `Canvas::mirror` puts everything on the other side, and `add_hit` does the same with the places that can be clicked. What has to keep its direction, like the buttons and the time bar of a song, is drawn inside `same_way`.
- Without a `language` line in the settings file the island uses the language of Windows, or English if it is neither of the two. The installer begins with the language of the settings that are there and writes the chosen one (`settings::keep_language`) once the silent part has succeeded. `cargo test live_language -- --ignored` tries that; give it an empty `APPDATA`.
- "Start with Windows" is a task that begins at sign-in (`startup.rs`), because the startup list waits for the desktop and then for its turn: 5 seconds in a measured start. The value in `Run` is used only where Windows refuses the task, and never beside it, or the second copy would open the island. An old value becomes a task at the first start. The installer calls `--moved-from <old exe>` and `--forget-startup`. The task runs behind the welcome of Windows, so `main` waits there for the desktop (`system::wait_for_desktop`).
- How quickly the island reacts is in `Speed::pace` in `settings.rs`.
- Icons come from Segoe Fluent Icons, or from Segoe MDL2 Assets on Windows 10.
- Windows' "Show animations" setting is not used to turn the animations off.
- The key of the microphone can be any key, so while it is chosen the island swallows everything: `on_char` writes nothing, no shortcut works, and Windows is asked for the new key only when it is let go. In front of a game the key is also asked for together with Ctrl and Shift, which are held there to run and to crouch.
