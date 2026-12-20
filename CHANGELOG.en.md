# Changelog

The format follows Keep a Changelog. Versions follow SemVer.

## [0.1.0] - 2026-12-20

First public release.

### Added

- Native BitTorrent client for Windows built with Rust (`eframe`/`egui` and `librqbit`).
- Settings button with a gear icon and a window in the app style: language, appearance theme, start with Windows (off by default), start minimized to tray, download and upload limits, stop seeding after ratio, pause after completion, and update checks. The theme toggle moved from the toolbar into Settings.
- File selection inside the torrent right in the Where to save? window: per-file checkboxes, Select all and Select none, recalculated total size, Download disabled when nothing is selected, and the choice is kept across restarts.
- Pause all or Resume all button in the speed console when there is more than one download.
- Tray notification when a download completes and overall progress on the app taskbar button.
- RustLoad icon in the system tray and a custom right-click menu in the app style: rounded corners, shadow, current download speed on top, then Pause downloads or Resume downloads, Open app, and Exit.
- The toolbar keeps the white Open .torrent button on the right; the save path and the settings gear moved to the left group.
- Automatic updates from GitHub: when a new version is out, an Update button with a hover animation appears, the installer is downloaded and SHA-256 verified, files are replaced silently, uninstall metadata is refreshed, and RustLoad restarts itself.
- After an update, a one-time What's new window explains the changes in the new version.
- Russian and English interface: the language follows Windows, a language chooser appears on first launch, and it can be changed later in Settings. Windows, statuses, errors, tray menu, notifications, and the chart are translated.
- Window size and position are remembered between launches.
- Destination folder prompt, per-torrent personal folder, and ` (2)`, ` (3)` suffixes on name collisions.
- Queue, pause, resume, retry, open folder, and removal with a choice to keep or delete files.
- Queue restoration after restart and one automatic retry for rows saved in the error state.
- Hardware auto-tuning for engine threads, peer limit, and concurrent initialization.
- System tray: closing the window during active downloads keeps them running, with Open and Exit in the tray menu.
- Flow logo and a 14-icon SVG set on a 24 grid, drawn as clean vector paths.
- Neutral dark and light palette with one orange-red accent.
- Installer with desktop and Start menu shortcut options, optional launch after install, app registration in Windows Search and Open With, uninstall script, and rollback on failure.
- Antivirus quarantine recovery with error 225 explanation and a check that `rustload.exe` still exists after installation.
- GitHub Actions: formatting, Clippy, tests, installer build, and release publishing on tags. Documentation, MIT license, and community files.

### Fixed

- Windows Defender false positive `Trojan:Win32/Bearfoos.B!ml` on the unsigned `rustload.exe`: both executables now carry full version metadata (ProductName, CompanyName, FileDescription, OriginalFilename, InternalName, LegalCopyright, versions, and repository URL) and an application manifest with `asInvoker`, long path support, and UTF-8.
