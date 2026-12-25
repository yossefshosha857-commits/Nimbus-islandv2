# Nimbus Island for Windows

By **Youssef Shosha**.

A small island of glass at the top of your screen. It shows the clock, your music with its lyrics, and your notifications, keeps what you copy and your screenshots, becomes a thin line in browsers, and shows the FPS in fullscreen games.

![Nimbus Island: a notification, the numbers in a game, lyrics in English and Arabic, the home page in clear and in white glass, the lyrics, copies and look pages, and the focus timer](assets/screenshot.png)

## Download

**[Download NimbusIsland-Setup.exe](../../releases/latest/download/NimbusIsland-Setup.exe)** (Windows 10 or 11, 64-bit)

1. Open the file you downloaded.
2. Windows may show a blue window that says "Windows protected your PC", because the program is new and not signed. Click **More info**, then **Run anyway**.
3. Click **Install**. No administrator password is needed.

The installer puts a **Nimbus Island** icon on your desktop. Double-click it to open the island, and double-click it again to close it.

To update, download the new file and run it; your settings stay. To remove the program, use **Settings > Apps > Installed apps** in Windows.

### بالعربي

1. حمّل الملف من [هنا](../../releases/latest/download/NimbusIsland-Setup.exe) وافتحه.
2. لو ظهرت شاشة زرقا مكتوب فيها "Windows protected your PC"، اضغط **More info** وبعدها **Run anyway**. بتظهر لأن البرنامج جديد ومش موقّع.
3. اضغط **Install** (أو **تنصيب**).

هتلاقي أيقونة **Nimbus Island** على الديسكتوب: دبل كليك يفتح البرنامج، ودبل كليك تاني يقفله.

## What it does

- **Compact pill** — shows the live clock. When music is playing it shows the cover art, track title and an equalizer. While a focus timer is active it shows the countdown.
- **Thin line in browsers** — while a browser is in front, the pill shrinks to a line about 5 pixels high, so it does not get in the way of your tabs. The line is green while music plays, and shows the progress of a focus timer in orange.
- **Home** — clock and date, battery level, and media controls for whatever app is playing on Windows (Spotify, browsers, Media Player, and other apps that support Windows media controls). It also has master volume and mute.
- **Lyrics** — while a song plays, the pill shows the line that is being sung. The Lyrics page shows the whole text and moves along with the song.
- **Notifications** — when a Windows notification arrives, the pill grows for a few seconds and shows who it is from and what it says. It stays quiet in games, fullscreen films and presentations.
- **Copies** — texts, screenshots, pictures and files you copy are kept in one list. Click an entry to copy it again, then paste it where you want.
- **Focus** — a 15, 25, 45 or 60 minute timer with pause, resume and reset. A short chime plays when it ends.
- **Calendar** — a month view with today highlighted.
- **Looks** — fifteen looks and ten plain colours. Glass, Frost, Outline and Snow are real glass: they blur what is behind them and bend it at the edge. Midnight, Gold, Forest, Cat, Galaxy, Aurora, Ocean, Sunset, Sakura, Lava and Retro are painted. The plain colours are Black, Graphite, White, Blue, Teal, Green, Purple, Pink, Red and Brown.
- **Floating or attached** — the island floats a little below the edge of the screen, or hangs from it without a gap. You choose in the menu.
- **Gaming mode** — when a game opens in fullscreen, the island shows FPS, CPU, GPU and RAM as plain numbers. It never reacts to the mouse there: clicks go through to the game.
- **Private** — only the search for lyrics uses the internet, and you can switch it off. See [Lyrics](#lyrics). To draw the glass, the island looks at the part of the screen behind it. That picture is never saved or sent.

## Using it

- Hover over the pill to open it. Move the mouse away to fold it.
- In a browser, rest the mouse on the line at the very top edge of the screen for about a third of a second. Passing over it, or clicking a tab there, does not open it.
- Use the five round buttons for Lyrics, Copies, Look, Focus and Calendar, and the back arrow to return.
- In Copies, scroll with the mouse wheel or the arrows. The × removes one entry, and **Clear** removes everything after a second click.
- **Click the icon next to the Windows clock** to bring the island up.
- **Right-click the island or that icon** for the menu: Gaming mode, Thin line in browsers, Show notifications, Keep copies and screenshots, Show lyrics, Gap above the island, Look and colour, Restart as administrator (for FPS), Start with Windows, and Quit.

## Lyrics

Lyrics come from [lrclib.net](https://lrclib.net), a free service that needs no account. It has a great many songs, Arabic ones too, but not every song.

- When a song starts, its title and artist are sent to lrclib.net to find the text. Nothing else is sent, and nothing about you or your PC is added.
- In browsers this only happens when the title looks like a song, for example "Artist - Song" or "Official Video". Ordinary videos are not looked up.
- To stop it, right-click the island and switch off **Show lyrics**. The island then never uses the internet.
- Sometimes the service only has the text without times, or for a recording of another length. The text is then on the Lyrics page, where you can scroll it, and the pill keeps showing the title.
- In browsers the island is a thin line, so the lyrics show when you go to another program or open the Lyrics page.

## Your copies stay private

The list is kept on this PC only, for your Windows account, also after a restart. Texts are encrypted by Windows; screenshots and pictures are normal picture files in `%LOCALAPPDATA%\NimbusIsland\clips`.

- The newest 40 entries are kept, up to 100 MB. Older ones are deleted by themselves.
- Passwords copied from most password managers are not kept, because those programs mark them as private. A password you copy from anywhere else is kept like any other text, so remove it with the × if you do not want it there.
- To stop keeping copies, right-click the island and switch off **Keep copies and screenshots**.

## Gaming mode

Gaming mode starts by itself when a fullscreen game is in front, and stops when you leave it. Browsers, video players, chat apps, file managers and programs that replace Windows Explorer do not start it. You can switch it off in the menu.

- The numbers have one colour and stay in their places. There are no bars or gauges.
- The gap above the island stays as you chose it.
- Glass is plain see-through glass during a game and in fullscreen films. The blur would cost time that belongs to the game.
- While a game is open nothing opens the island: not the mouse, not the icon next to the clock and not a focus timer that ends.

**FPS needs administrator rights.** Windows only lets such programs read the frame rate of a game. Without them the island shows `--` for FPS and the rest still works. Right-click the icon next to the clock and choose **Restart as administrator (for FPS)**.

**Use borderless or windowed fullscreen.** A game in *exclusive* fullscreen takes over the whole display, so no normal window can be shown above it. If the numbers do not appear, change that in the game's video settings.

## Troubleshooting

- **The pill does not appear** — look for the island icon next to the Windows clock and click it.
- **Notifications do not appear** — right-click the island. If the menu says that Windows blocks them, click that line and allow notification access on the page that opens.
- **A screenshot is not in the list** — it must reach the clipboard. `PrtScn`, `Win+Shift+S` and `Win+PrtScn` do that; a tool that only saves a file does not.
- **No lyrics** — open the Lyrics page; it says why. Either lrclib.net does not have the song, or the player reports a title that cannot be matched.
- **Nothing in the music card** — start playback in a supported app and wait a second. Some apps do not offer previous/next, so those buttons stay dimmed.
- **FPS shows `--`** — wait a couple of seconds after the game starts, then restart the program as administrator as described above. A game that pauses (loading screen, menu) shows `--` until it draws frames again.
- **The glass is only see-through, without a blur** — that is on purpose in games, in fullscreen films and on the thin line. If it happens everywhere, restart the program.
- **The game name looks generic** — when an app has no product description, the name comes from its file name.
- **More than one screen** — the island stays on the primary display.

## Credits

- Made by **Youssef Shosha**.
- FPS is measured with [PresentMon](https://github.com/GameTechDev/PresentMon) 2.6.1 by Intel (MIT licence). See [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
- Lyrics are provided by [lrclib.net](https://lrclib.net). They belong to their owners.
- To build it from the source code, see [DEVELOPMENT.md](DEVELOPMENT.md).
