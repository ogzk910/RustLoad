# Changelog

The format follows Keep a Changelog. Versions follow SemVer.

## [0.2.1] - 2026-12-23

### Added

- Security section in Settings: post-download file check (off by default) that computes SHA-256 for downloaded files and scans the folder with local Microsoft Defender on Windows. Results are shown in the download row, and hashes can be copied.

### Fixed

- The window no longer freezes on close: stopping the librqbit session no longer blocks the UI for a second, and closing during post-download checks does not wait for background tasks.

## [0.2.0] - 2026-12-21

### Added

- macOS (universal Apple Silicon and Intel) and Linux x64 builds: `RustLoad-macos-universal.zip` and `RustLoad-linux-x64.tar.gz`.
- Start at login on macOS (LaunchAgent) and Linux (`~/.config/autostart`), opening folders and links with system tools, and clipboard reading through `pbpaste`, `wl-paste`, `xclip`, or `xsel`.
- In macOS and Linux builds, update settings open the GitHub releases page.

### Changed

- Release file names now include OS and architecture: `RustLoad-Setup-windows-x64.exe`, `RustLoad-windows-x64.exe`, `RustLoad-linux-x64.tar.gz`, `RustLoad-macos-universal.zip`, and a `.sha256` file next to each archive.
- CI and the release workflow build and test on Windows, Linux, and macOS.
- Data locations: `~/Library/Application Support/RustLoad` on macOS, `$XDG_DATA_HOME/RustLoad` or `~/.local/share/RustLoad` on Linux.
- The autostart setting is labeled Start at login on every platform.

## [0.1.0] - 2026-12-21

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
- Flow logo and a 16-icon SVG set on a 24 grid, drawn as clean vector paths, including the settings gear and the upload arrow.
- Neutral dark and light palette with one orange-red accent.
- Magnet links: accepted as arguments, through a second instance, via the registered `magnet:` handler, and from the clipboard with the Paste magnet button or `Ctrl+V`, with a cancellable metadata wait and the shared file and folder picker afterwards.
- Visible seeding after 100%: Seeding status, upload speed, ratio, and uploaded amount; pause stops seeding, while the ratio limit and pause-after-completion show Completed.
- Download queue: Concurrent downloads setting and Queued status. Unfinished downloads start in the order they were added, active downloads are not preempted, and seeding or completed torrents do not take download slots.
- Network settings: listening port (empty means 42413 or a free port), SOCKS5 proxy, and UPnP toggle. Changes apply after restart; if an explicit port is busy, RustLoad picks a free port and shows a notice.
- Russian and English installer with edited wording, `magnet:` association with rollback on failure, and removal of `rustload.exe` firewall rules on uninstall.
- Release signing: free SignPath Foundation certificate for open source projects; the release workflow submits `RustLoad.exe` and `RustLoad-Setup.exe` to SignPath after manual approval, and publishes unsigned files when SignPath secrets are not configured. Local `scripts\sign-file.ps1` and `scripts\build.ps1` still support a PFX or certificate thumbprint with timestamping.
- `CODE_SIGNING.md` code signing policy and `PRIVACY.md` privacy policy; Check for updates at startup option in both the installer and Settings so automatic update checks can be disabled.
- Installer with desktop and Start menu shortcut options, optional launch after install, app registration in Windows Search and Open With, uninstall script, and rollback on failure.
- Antivirus quarantine recovery with error 225 explanation and a check that `rustload.exe` still exists after installation.
- GitHub Actions: formatting, Clippy, tests, installer build, and release publishing on tags. Documentation, MIT license, and community files.

- Test infrastructure cleans temporary folders after crashes and excludes test binaries from Windows Error Reporting so snapshot tests do not leave dumps in `CrashDumps`.

### Fixed

- Windows Defender false positive `Trojan:Win32/Bearfoos.B!ml` on the unsigned `rustload.exe`: both executables now carry full version metadata (ProductName, CompanyName, FileDescription, OriginalFilename, InternalName, LegalCopyright, versions, and repository URL) and an application manifest with `asInvoker`, long path support, and UTF-8.
