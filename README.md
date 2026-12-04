# CheckList

A Windows to-do list that pulls assignments from Canvas, cleans up their names, and groups them by class.

- Assignments and tests from Canvas, sorted by class or by date
- Overdue work from the last two weeks, in red
- Your own assignments, with edit and delete
- Canvas announcements, with task-like sentences highlighted
- Homework and quiz dates pasted from a teacher's Google Doc schedule
- Search, keyboard shortcuts, a check-off sound, and automatic updates

## Install

Download `CheckList.exe` and run it. It installs itself to `%LOCALAPPDATA%\Programs\CheckList`, adds Start menu and desktop shortcuts, and opens. Windows may warn that the app is unrecognized the first time; choose **More info → Run anyway**.

Your Canvas token and settings are stored in `%USERPROFILE%\.canvas-todo` and never leave your computer except to talk to Canvas.

To uninstall, use **Settings → Apps → Installed apps → CheckList**.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `N` | Add an assignment |
| `R` / `F5` | Refresh from Canvas |
| `/` or `Ctrl+F` | Search |
| `1`–`4` | Assignments, Tests, All, Announcements |
| `Esc` | Close panels / clear search |

## Updates

The app checks `latest.json` in this repo when it starts and every six hours. If a newer version is listed, it downloads `CheckList.exe`, checks its SHA-256, swaps itself, and offers a restart.

To release: `./build.sh 1.0.1 "What changed"`, then commit `CheckList.exe`, `latest.json` and the source.

## Build

Requires Go 1.24+. `./build.sh <version> "<notes>"` cross-compiles from any OS.
