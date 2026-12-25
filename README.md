<div align="center">

<img src="package/content/Assets/logo.png" width="88" alt="MoonIsland's logo">

# 月亮岛 (MoonIsland)

**An aurora-glass Dynamic Island and dock for Windows 10 (1809+) and Windows 11. One small file, written in Rust.**

> **月亮岛 MoonIsland** 采用赛博极光视觉体系（深墨紫玻璃 + 电光紫 `#7C5CFF` / 极光青 `#00F0D0`），
> 11 套内置主题、图标、文案与包身份全部独立设计；完整保留灵动岛、玻璃 Dock、
> 音乐、搜索、剪贴板、日历提醒、便签、工具箱等能力，并增强截图体验：
> - **截图快捷键自定义**：设置 → 标签页，点最后一个芯片后按下想用的组合键即可录制（支持 F1–F24 单键与 Ctrl/Alt/Win 组合），搜索与截图均支持
> - **截图就地编辑**：矩形、椭圆、箭头、画笔、高亮、马赛克、文字（含中文输入法）、撤销/重做、选区手柄、6 色
> - **长截图**：选区长按工具栏向下箭头，缓慢滚动页面，Enter 完成自动拼接
>
> 源码与发行版：[https://github.com/liaoxingwang/MoonIsland](https://github.com/liaoxingwang/MoonIsland)

[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)
![Windows 10/11](https://img.shields.io/badge/Windows-10%201809%2B%20%7C%2011-0078D4)
![Aurora](https://img.shields.io/badge/theme-aurora-7C5CFF)

### [⬇ Download MoonIsland-Setup.exe](https://github.com/liaoxingwang/MoonIsland/releases/latest/download/MoonIsland-Setup.exe)

[国内高速镜像下载](https://gh-proxy.com/https://github.com/liaoxingwang/MoonIsland/releases/latest/download/MoonIsland-Setup.exe)

![The island opens with music, a reminder is typed, a file is dropped on the shelf, and the pointer goes along the dock](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/film.webp)

</div>

MoonIsland sits at the top of your screen as a small pill with the time. Point
at it and it opens: music, search, clipboard history, notes, reminders, quick
settings and more. If you like, it also replaces the taskbar with a glass dock.

- **Light.** The download is about 3 MB. It usually takes 15 to 40 MB of memory
  and next to no processor time.
- **Private.** No account and no tracking. What it keeps stays in one folder on
  your PC.
- **Out of the way.** It hides for games and fullscreen videos, and shrinks to
  a thin line over maximised windows. It can also hide completely until you
  point at it, which is good for OLED screens.

![The closed island](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/closed.png)

## Contents

[Install](#install) · [The island](#the-island) · [The dock](#the-dock) ·
[File preview](#file-preview) · [Updates](#updates) · [Uninstall](#uninstall) ·
[What goes online](#what-goes-online) · [Your data](#your-data) ·
[Questions](#questions) · [Build it yourself](#build-it-yourself) · [Contributing](#contributing) · [Licence](#licence)

## Install

You need Windows 10 version 1809 (build 17763) or newer, including every
Windows 11 build. Windows 11-only effects (Mica, rounded corners, host
backdrop blur) and the signed sparse package for the notification broker
(Windows 10 2004+) are enabled automatically when the OS supports them; older
Windows 10 builds use the built-in glass fallback and UI Automation for
notifications. There are two ways to install. Pick one, not both:
only one copy runs at a time, and each has its own settings.

### With the setup file

1. Download
   [MoonIsland-Setup.exe](https://github.com/liaoxingwang/MoonIsland/releases/latest/download/MoonIsland-Setup.exe)
   and open it.
2. Windows may say "Windows protected your PC", because the file isn't signed
   with a paid certificate. Click **More info**, then **Run anyway**.
3. Choose a folder if you want another one, and click **Install**.
4. Windows asks for permission once. Say **Yes** if you want notifications in
   the island. With **No**, everything else still works, and you can allow it
   later in the Notifications tab.

That's all. MoonIsland starts right away, and again each time you sign in. You
can switch that off in Settings.

<img src="https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/setup.png" width="520" alt="The setup window">

<details>
<summary><b>What is that one permission for?</b></summary>

Windows lets an app read notifications only if the app belongs to a *package*,
and takes a package only if it trusts the certificate that signed it.
MoonIsland carries a tiny package with its own certificate. Adding the
certificate to this PC's "Trusted People" needs an administrator's Yes. The key
behind the certificate signed this one package and was then destroyed, so
nothing else can be signed with it. Uninstalling takes both away again.

</details>

On PCs with **Smart App Control** switched on, Windows may block the setup
altogether, as it does with most small unsigned apps.

### Portable, without installing

Download
[MoonIsland-portable-x64.zip](https://github.com/liaoxingwang/MoonIsland/releases/latest/download/MoonIsland-portable-x64.zip),
unzip it anywhere and open `moonisland.exe` inside. It is the same app: its
settings stay in a `data` folder beside it, and updates replace it where it is.

## The island

Point at the pill to open it. Right-click MoonIsland's icon near the clock for
Settings. Every tab can be switched on or off there. MoonIsland speaks 11
languages: English, Deutsch, Español, Français, हिन्दी, 日本語, 한국어, Português
(Brasil), Русский, Türkçe, Tiếng Việt and 简体中文. It follows Windows, or pick one
in **Settings, General**.

| | |
|---|---|
| **Music**: whatever plays on your PC, with a seek bar, volume and, if you like, synced lyrics. The closed island can show the time beside the music.<br>![Music](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/music.png) | **Search** (Alt+Space): apps, settings and files. With nothing typed, the last 10 things you opened.<br>![Search](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/search.png) |
| **AI**: ChatGPT, Claude, Gemini and others, one click away in your browser.<br>![AI](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/ai.png) | **Calendar**: the month, and reminders. Write "call mum 6pm", and the island tells you then.<br>![Calendar](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/calendar.png) |
| **Notes**: write something down. It is saved by itself.<br>![Notes](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/notes.png) | **File shelf**: drop files on the island, go to another folder or app, and drag them out again.<br>![File shelf](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/shelf.png) |
| **Widgets**: weather, your drives and a timer.<br>![Widgets](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/widgets.png) | **Wallpapers**: sections such as Calm, Nature and Space, cut to your screen. "Daily" brings a new one every day.<br>![Wallpapers](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/wallpapers.png) |
| **Tools**: screenshots, and files into other formats.<br>![Tools](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/tools.png) | **Task Manager**: what your PC is doing, and an ✕ to end an app.<br>![Task Manager](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/taskmgr.png) |
| **Screen time**: how long you used each app, today and in the last 7 days.<br>![Screen time](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/screentime.png) | **Clipboard**: what you copied, to paste, pin, search or drag out.<br>![Clipboard](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/clipboard.png) |
| **Notifications**: the same ones as in Windows' notification centre. A small count on the closed island says how many are new; click one to open its app, or swipe it aside.<br>![Notifications](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/notifications.png) | **Quick Controls**: volume, brightness, Wi-Fi, Bluetooth, night light and more.<br>![Quick Controls](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/controls.png) |

**Todo**: tasks to tick off. Write "pay rent friday" and it gets that day; overdue ones turn red, and done ones fold away under "3 done".

**Popups**: volume, brightness, microphone, Caps Lock, Bluetooth devices,
reminders and new notifications show in the island for a moment. A Wi-Fi
network joined or left, and a Bluetooth device going away, can too: both are
off at first, in **Settings, Popups**.

**Colours**: in **Settings, Appearance** there are several sets. "Wallpaper"
takes its colour from your desktop picture and changes with it.

*The pictures are drawn by the app itself with made-up content.*

### Keys

| Key | What it does |
|---|---|
| Alt+Space | Search. Enter opens, Ctrl+Enter shows the file's folder, Esc closes |
| Ctrl+Print Screen | Screenshot: drag over an area or click a window, then mark it (boxes, arrows, a pen, highlights, mosaic, text), or scroll on for a long screenshot; Enter keeps and copies, Esc nothing |
| Space on a file in Explorer | Preview |
| Win+1 to Win+9 | The dock's apps, while the dock is on |

Search and screenshots can have keys of your own, or none, in Settings: click
the chip after the presets and press the keys you want (Ctrl, Alt or Win with
any key, or a function key alone, such as F1). Esc cancels. Alt+Space
normally opens a window's menu; that comes back when you pick another key.

### Reminders

Type what and when into the box in the Calendar tab, and press Enter. While you
type, the line above says what was understood.

| You write | You are told |
|---|---|
| call mum 6pm | today at 18:00, or on the day you picked in the calendar |
| dentist tomorrow 9:30 | tomorrow at 9:30 |
| report friday 10am | next Friday at 10:00 |
| tea in 5 min | five minutes from now |

Days with a reminder have a dot. If the island is hidden at that time, for
example behind a game, you hear the sound and see the reminder afterwards. If
the PC was off, you see it at the next start.

### Your calendars

The Calendar tab can show the events of Google Calendar, Outlook or Todoist
too, each calendar with a colour of its own. In **Settings, Calendar**, pick
where your calendar is, follow the three steps to copy its secret link, and
press **Paste link**: MoonIsland checks it at once and says how many events it
found. There is no sign-in, and MoonIsland only reads the calendar, every half
hour. Ten minutes before an event, the island says so; that can be switched
off on the same page.

### The file shelf

Hold the files over the pill until it opens, and drop them on "Keep on the
shelf". They stay where they are; the shelf only remembers them. The switch at
the top says what dragging out does:

- **Copy**: like copy and paste. The original stays, and the file stays on the
  shelf for the next place.
- **Move**: like cut and paste. The file goes to the new folder and leaves the
  shelf.

### Convert files

Open the Tools tab and choose files, or drag files onto the island and drop them
on "Convert". The new file goes next
to the original, which is never changed or overwritten.

| From | Into |
| --- | --- |
| Pictures | PNG, JPG, TIFF, BMP, or one PDF of several |
| Sound | MP3, M4A, WAV, FLAC |
| Video | MP4, a smaller MP4, or just the sound |
| PDF | Word, text, a picture of each page |
| Word, RTF, ODT, text | PDF, Word, text, RTF, pictures |
| Excel, ODS, CSV | PDF, Excel, CSV (a file for each sheet) |
| PowerPoint, ODP | PDF, PowerPoint, pictures |

Documents need Microsoft Office or LibreOffice (free) on the PC. Pictures,
sound, video and PDF pages need nothing. Everything happens on your PC. Files
with a password, and videos Windows can't play, can't be converted.

### Quick Controls

A click on a tile switches it. The **›** opens a page inside the island: Wi-Fi
networks, Bluetooth devices, accessibility, projecting and casting. Scroll over
the tiles for the second page. What your PC doesn't have, such as Wi-Fi on a
desktop with a cable, is grey and comes last.

## The dock

![The dock](https://cdn.jsdelivr.net/gh/liaoxingwang/MoonIsland@master/docs/pictures/dock.png)

Off at first. Switch it on in **Settings, Taskbar**, and it takes the place of
Windows' taskbar:

- your pinned apps, running apps, and live previews of their windows
- tray icons, battery, microphone, and a clock if you want one
- unread notifications counted on the apps
- at the bottom, top, left or right, on one screen or all
- hanging from the edge like the island, or floating
- hidden while a window is maximised, always, or never

Drag apps to reorder them. Drop a file on an app to open it there.
Right-click the Start button for Windows' quick links menu (as Win+X), and an
app for its Jump List (recent items and tasks), plus **End task** when it is on in Windows' settings. To get
Windows' own taskbar back, right-click the dock or MoonIsland's tray icon.
Right-clicking the dock also gives Windows' Task Manager, Settings, Pause
notch, Restart and Quit,
so the tray icon can be switched off in **Settings, General** while the dock
is on; with the dock off the icon stays, since it is then the way to Settings
and Quit. If MoonIsland
ever stops unexpectedly, Windows' taskbar comes back by itself.

## File preview

Select a file in Explorer or on the desktop and press **Space**. The arrow keys
go on to the next file; Space or Esc closes it.

## Updates

MoonIsland looks for a new version on its own GitHub releases
every ten minutes. When there is one, an **Update** button shows in the island.
One click puts it in place, and your settings stay. Nothing is installed without that click, and only
updates signed with this project's own key are accepted.

To look right now: **Settings, Data & about**. To switch it off: **Settings,
General**.

## Uninstall

**Windows Settings, Apps, Installed apps, MoonIsland, Uninstall.** You can keep
your settings and history, or delete them too.

## What goes online

Only this. There is no account and no tracking, and nothing about you or your
files is sent.

| Service | When | What it gets |
|---|---|---|
| GitHub | every ten minutes, with "Look for updates" on | a request for the newest version |
| Open-Meteo | in the Widgets tab, once you typed a place | that place |
| Wallhaven, Picsum, Bing | in the Wallpapers tab, and once a day with "Daily" on | the section you look at |
| LRCLIB | while music plays, with "Synced lyrics" on (off at first) | the song's title and artist |
| Your calendar's service (Google Calendar, Outlook, Todoist) | every half hour, once you pasted its link in Settings, Calendar | a request for that calendar, by its link |
| Google | only when you pick "Search the web for …" | the words you typed |

As with any website, these services see your internet address. The whole
[privacy page](PRIVACY.md) is short, too.

## Your data

Everything is in the `data` folder next to `moonisland.exe`. Unless you chose
another folder, that is `%LOCALAPPDATA%\Programs\MoonIsland\data`.

| What | Where |
|---|---|
| Settings | `config.toml` |
| Clipboard history (at most 200 items; pictures at most 200 MB) | `clipboard\` |
| Screenshots, until you delete them | `screenshots\` |
| Wallpapers you picked, and a copy of your own one | `wallpapers\` |
| The last things opened from Search | `search.json` |
| Notes | `notes.json` |
| Reminders, until a week after their time | `reminders.json` |
| The links of the calendars you follow, always encrypted (their events are not kept) | `calendars.json` |
| Where the files on the shelf are, not the files themselves | `shelf.json` |
| How long each app was in front and in the background, for at most 14 days | `screentime.json` |

Copies from password managers are encrypted, so only your Windows account can
read them. You can also leave them out, in Settings.

**Screen time** never leaves your PC. It counts only names of apps and minutes,
not what you do in them. "Background" is how long an app ran behind another one,
also in the tray, while you were at the PC; it counts for apps you have opened in
the last days, and isn't part of the total. To stop it, switch the tab off in **Settings, Tabs**; the
bin in the tab deletes what was counted.

## Questions

**I see every notification twice.** Windows still shows its own banner. Turn
off "Show notification banners" in Windows Settings, System, Notifications.

**A song doesn't show up.** The app that plays it must appear in Windows' own
media controls. Browsers, Spotify and most players do.

**Something is wrong.**
[Open an issue](https://github.com/liaoxingwang/MoonIsland/issues) and say what
you did, what happened, and your Windows version.

## Build it yourself

You need [Rust](https://rustup.rs) with the Visual Studio C++ build tools.

```powershell
git clone https://github.com/liaoxingwang/MoonIsland
cd MoonIsland
cargo test
cargo build --release
```

`target\release\moonisland.exe` is the app. Renamed to `MoonIsland-Setup.exe`
it is the setup. How the code is put together and how releases are made is in
[CLAUDE.md](CLAUDE.md), for people as well as for coding agents.

## Contributing

Want to help? Thank you! Here is how it works:

1. Pick an [open issue](https://github.com/liaoxingwang/MoonIsland/issues), or
   open one first if yours isn't there.
2. Open a pull request that names it (`Fixes #123`). It gets checked, tested
   and merged if all is well.
3. **Keep it small: one fix or one feature per pull request**, not 10 or 15
   issues together. Small ones are checked and merged much sooner.
4. Fill in the pull request template and follow
   [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

[MIT](LICENSE). The logos in `res/brands` belong to their owners and are only
used to point to their services; see
[res/brands/LICENSE.txt](res/brands/LICENSE.txt). MoonIsland has nothing to do
with Microsoft, Apple or any of the services it links to.
