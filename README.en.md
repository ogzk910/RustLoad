<p align="center">
  <img src="assets/icon-256.png" width="112" height="112" alt="RustLoad logo">
</p>

<h1 align="center">RustLoad</h1>

<p align="center">A native torrent client for Windows, macOS, and Linux that opens <code>.torrent</code> files and magnet links and starts downloading right away.</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-0B1114"></a>
  <img alt="Windows, macOS and Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-0B1114">
  <img alt="Rust 1.100+" src="https://img.shields.io/badge/rust-1.100%2B-0B1114">
  <a href="https://www.donationalerts.com/r/ogzk"><img alt="Support the author" src="https://img.shields.io/badge/support-author-FF7A59"></a>
</p>

<p align="center">English · <a href="README.md">Русский</a></p>

![RustLoad: native torrent client for Windows, macOS and Linux](docs/rustload-overview.png)

## What it is

RustLoad opens `.torrent` files and magnet links, shows downloads with speed and progress, and runs on Windows, macOS, and Linux. The Windows build includes a system tray, notifications, taskbar progress, and automatic updates. No administrator rights, accounts, telemetry, or ads.

## Features

- Magnet links and `.torrent` files: button, drag and drop, `Ctrl+O`, double click, clipboard paste, and a registered `magnet:` handler. Choose the destination folder and files before adding.
- Downloading and seeding: pause, resume, retry, speed limits, visible seeding after 100%, and stop rules for ratio or completion.
- Queue: configure concurrent downloads, keep FIFO order, and restore the queue, pauses, and progress after restart.
- Network: listening port, SOCKS5 proxy, and UPnP. Network settings apply after restart.
- Post-download file check (off by default): the Security section of Settings can enable SHA-256 computation for downloaded files and a local Microsoft Defender scan of the folder on Windows.
- Tray and notifications in the Windows build: minimize to tray during active downloads, completion notification, and taskbar progress.
- Russian and English interface, light and dark themes, start at login, and start minimized to tray on Windows.
- Automatic updates in the Windows build: version check, installer download with SHA-256 verification, and a What's new window after updating. In macOS and Linux the updates button opens the GitHub releases page.
- Windows installer: desktop and Start menu shortcuts, `.torrent` and `magnet:` associations, Uninstall Programs entry, and uninstallation that removes associations and firewall rules.
- `librqbit` engine: DHT, trackers, TCP and uTP, UPnP, fastresume, and a hardware auto profile.

## Screenshots

| Main window | Destination and file selection |
| --- | --- |
| ![Main window](docs/screenshots/app-dark.png) | ![Destination and file selection](docs/screenshots/add-dark.png) |

| Settings | Installer |
| --- | --- |
| ![Settings](docs/screenshots/settings-dark.png) | ![Installer](docs/screenshots/setup-dark.png) |

The light theme and other screens are in [docs/screenshots](docs/screenshots).

## Installation

### Windows x64

1. Download `RustLoad-Setup-windows-x64.exe` from [Releases](../../releases).
2. Run the installer. Administrator rights are not required.
3. Choose the options you need: `.torrent` and `magnet:` associations, shortcuts, launch after installation, and update checks at startup.
4. Click Install. If automatic launch is enabled, the installer opens RustLoad and closes itself.

If Windows keeps another handler for `.torrent`, the installer warns about it on the last screen. The installer language follows Windows or the saved RustLoad language.

Default installation files: `%LOCALAPPDATA%\Programs\RustLoad`. Data and logs: `%LOCALAPPDATA%\RustLoad`. Downloads: `%USERPROFILE%\Downloads\RustLoad`; the folder can be changed in the app.

Running `RustLoad-Setup-windows-x64.exe` again when RustLoad is already installed opens the uninstall screen. Uninstallation removes the app files, shortcuts, `.torrent` and `magnet:` associations, `rustload.exe` firewall rules, and the uninstall entry. Downloads and data in `%LOCALAPPDATA%\RustLoad` are kept. If the build includes a feedback form, the installer opens it in the browser after uninstallation.

Portable build without installation: `RustLoad-windows-x64.exe`.

### macOS

1. Download `RustLoad-macos-universal.zip` from [Releases](../../releases), unpack it, and move `RustLoad.app` to Applications.
2. The app is not signed with an Apple Developer ID certificate, so on first launch open it with the right mouse button and Open, or allow it in System Settings, Privacy and Security.
3. Data and logs: `~/Library/Application Support/RustLoad`. Downloads: `~/Downloads/RustLoad`.

The build is universal and runs on Apple Silicon and Intel.

### Linux x64

1. Download `RustLoad-linux-x64.tar.gz` from [Releases](../../releases) and unpack it:
   ```bash
   tar -xzf RustLoad-linux-x64.tar.gz
   ./rustload
   ```
2. A graphical session with OpenGL support is required (X11 or Wayland).
3. Data and logs: `$XDG_DATA_HOME/RustLoad` or `~/.local/share/RustLoad`. Downloads: `~/Downloads/RustLoad`.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org). Windows builds are produced in GitHub Actions and signed through SignPath after manual approval. Until the SignPath Foundation application is accepted, they are published unsigned. The macOS build has an ad-hoc signature only, and the Linux build is unsigned.

- [CODE_SIGNING.md](CODE_SIGNING.md): signing policy, roles, build process, and local signing.
- [PRIVACY.md](PRIVACY.md): what data the app and update checks send.

Verify the SHA-256 of every downloaded file against the `.sha256` file next to it. While the Windows build is unsigned, Windows Defender may flag `rustload.exe` as `Trojan:Win32/Bearfoos.B!ml`; if the checksum matches, send the file to Microsoft as a false positive. Installer error 225 means Defender blocked the launch: allow the file and click Retry.

## Updates

In the Windows build, the app checks the latest GitHub release at startup (when enabled) and by the Check for updates button in Settings. If a newer version is available, an Update button appears in the toolbar: it downloads `RustLoad-Setup-windows-x64.exe` and the `.sha256` file, verifies the checksum, starts the installer in silent `--update` mode, replaces `rustload.exe` and `uninstall.ps1`, updates the uninstall entry, and restarts the app with `--whats-new`. After restart, the What's new window is shown once.

In macOS and Linux builds, Settings shows an Open releases button that opens the GitHub releases page in the browser.

The repository used for update checks is set by the `RUSTLOAD_UPDATE_REPO` environment variable at build time (in GitHub Actions it is `${{ github.repository }}`). Local builds default to `ogzk910/RustLoad`.

## Tray and closing the window

In the Windows build, if there is an active download when the window is closed, RustLoad hides in the system tray and shows a notification. The download continues in the background. The tray menu shows speed, Pause downloads or Resume downloads, Open app, and Exit. Without active downloads, closing the window exits the app. The macOS and Linux builds do not have a tray yet, so closing the window exits the app.

## Under the hood

RustLoad is written in Rust without WebView2, Node.js, or Python, does not change system settings, and does not install drivers.

- Engine and interface run in separate threads. The `librqbit` session, DHT, and its threads are created lazily when the first torrent is added.
- In a visible window the snapshot updates 4 times per second; in a minimized window and tray it updates once per second, with no redraw in the tray.
- Release builds use `opt-level = 3`, LTO, one codegen unit, and `panic = "abort"`.

Download speed depends on the torrent, trackers, and network.

## Building

Requires Rust 1.100 or newer, Visual Studio Build Tools on Windows or X11/Wayland system libraries on Linux. Pillow is needed only for regenerating icons.

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -NoSign
```

To build the app binary on any platform without the Windows installer:

```bash
cargo test --lib -- --skip snapshots
cargo build --release --bin rustload
```

Windows build outputs:

- `dist\RustLoad-Setup-windows-x64.exe`: installer
- `dist\RustLoad-windows-x64.exe`: portable build without installation
- `dist\RustLoad-Setup-windows-x64.exe.sha256`: installer checksum

Regenerate the icon and `assets\logo.svg` from the source geometry:

```powershell
python scripts\generate_icon.py
```

End-to-end check of a real install and uninstall in the current Windows user profile:

```powershell
cargo test --release install::tests::real_install_and_uninstall_roundtrip -- --ignored
```

The test installs the app into `%LOCALAPPDATA%\Programs\RustLoad`, changes the `.torrent` association in `HKCU`, and runs `uninstall.ps1`, so run it deliberately.

## Project layout

- `src/engine.rs`: `librqbit` engine, download queue, restore, auto profile, limits, seeding rule, file selection, and pause all.
- `src/app.rs`, `src/app_ui.rs`: app window, actions, rendering of Settings, Updates, What's new, and kittest snapshots.
- `src/i18n.rs`, `src/changelog.rs`: Russian and English languages, system language detection, and changelog parsing.
- `src/update.rs`, `src/startup.rs`, `src/taskbar.rs`: GitHub update checks and downloads, autostart, and taskbar progress.
- `src/chrome.rs`, `src/brand.rs`, `src/icons.rs`, `src/theme.rs`: frameless window, logo, icons, and palette.
- `assets/brand/` and `assets/icons/`: vector masters for the Flow logo and system SVG icon set.
- `src/tray.rs`, `src/tray_menu.rs`: tray icon, custom rounded card menu, completion notifications, and opening links.
- `src/install.rs`, `src/payload.rs`, `src/setup_ui.rs`, `src/bin/rustload-setup.rs`: Windows installer, silent update mode, and payload with SHA-256.
- `src/ipc.rs`: forwarding paths to a running instance with a token and protocol check.
- `scripts/build.ps1`, `scripts/sign-file.ps1`, `scripts/generate_icon.py`: build, local signing, and graphics generation.
- `tests/snapshots`: reference UI snapshots.
- `docs/BRAND.md`: logo, palette, typography, and visual decisions.
- `docs/rustload-overview.png`: overview infographic for the README.
- `CODE_SIGNING.md`, `PRIVACY.md`: code signing policy and privacy policy.
- `README.md`, `README.en.md`: project description in Russian and English.
- `CHANGELOG.md`, `CHANGELOG.en.md`: changelog for the What's new window.
- `docs/prompts/astra-6.3-logo.md` and `docs/prompts/astra-6.3-icons.md`: prompts for new logo and SVG icon concepts.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security issues according to [SECURITY.md](SECURITY.md).

## Support the author

If RustLoad is useful, you can support the author on [DonationAlerts](https://www.donationalerts.com/r/ogzk). The same button is at the bottom of the app window.

## License

Code is distributed under the [MIT](LICENSE) license. Onest and IBM Plex Mono fonts are distributed under the SIL Open Font License; license texts are in `assets\fonts\`.
