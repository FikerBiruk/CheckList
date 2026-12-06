# CheckList

A Windows to-do list that pulls assignments from Canvas, cleans up their names, and groups them by class.

- A Today page with assignments and tests side by side, a progress ring, countdowns, and confetti when you finish the day
- A Plan board: drag work onto the day you'll actually do it
- Quick add from any app with Ctrl+Shift+Space: type "calc ws fri 7pm" and the class, day and time are filled in
- Evening reminders and a morning summary as Windows notifications, from the system tray
- Check-offs sync to Canvas's own To Do
- Mini mode: a small always-on-top window of today's list
- Notes and checklist steps on every assignment
- Assignments and tests from Canvas, sorted by class or by date
- Overdue work from the last two weeks, in red
- Your own assignments, with edit and delete
- Canvas announcements, with task-like sentences highlighted
- Homework and quiz dates from a teacher's Google Doc schedule, synced automatically through a small Apps Script in your own Google account, or updated in one click
- A page for each class, which you can rename
- Search, keyboard shortcuts, a check-off sound, and automatic updates
- Windows 11 look that follows your accent color and light or dark mode
- Personalize almost everything: theme, accent and class colors, text size, density, corners, check-off sounds, date and time formats, start page and more

## Install

Download `CheckList.exe` and run it. It installs itself to `%LOCALAPPDATA%\Programs\CheckList`, adds Start menu and desktop shortcuts, and opens. Windows may warn that the app is unrecognized the first time; choose **More info → Run anyway**.

Your Canvas token and settings are stored in `%USERPROFILE%\.canvas-todo` and never leave your computer except to talk to Canvas.

To uninstall, use **Settings → Apps → Installed apps → CheckList**.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `N` | Quick add |
| `Ctrl+Shift+Space` | Quick add from any app |
| `M` | Mini mode |
| `R` / `F5` | Refresh from Canvas |
| `/` or `Ctrl+F` | Search |
| `1`–`6` | Today, Plan, Assignments, Tests, Everything, Announcements |
| `Ctrl+,` | Settings |
| `Esc` | Close panels / clear search |

## Updates

The app checks `latest.json` in this repo when it starts and every six hours. If a newer version is listed, it downloads `CheckList.exe`, checks its SHA-256, swaps itself, and offers a restart.

To release: `./build.sh 1.0.1 "What changed"`, then commit `CheckList.exe`, `latest.json` and the source.

## Build

Requires Go 1.24+. `./build.sh <version> "<notes>"` cross-compiles from any OS. `third_party/go-webview2` is a copy of github.com/jchv/go-webview2 with two small additions (`transparent.go`, `pkg/edge/zoom.go`) for page background and text size.

## Credits

- [canvas-confetti](https://github.com/catdad/canvas-confetti) by Kiril Vatev, ISC License
- [go-webview2](https://github.com/jchv/go-webview2), MIT License
