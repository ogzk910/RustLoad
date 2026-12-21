<p align="center">
  <img src="assets/icon-256.png" width="112" height="112" alt="RustLoad logo">
</p>

<h1 align="center">RustLoad</h1>

<p align="center">A native Windows torrent client that opens <code>.torrent</code> files and magnet links and starts downloading right away.</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-0B1114"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0B1114">
  <img alt="Rust 1.100+" src="https://img.shields.io/badge/rust-1.100%2B-0B1114">
  <a href="https://www.donationalerts.com/r/ogzk"><img alt="Support the author" src="https://img.shields.io/badge/support-author-FF7A59"></a>
</p>

<p align="center">English · <a href="README.md">Русский</a></p>

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org). Release builds are produced in GitHub Actions and signed through SignPath after manual approval. Until the SignPath Foundation application is accepted, releases are published unsigned.

- Code signing policy, roles, and build process: [CODE_SIGNING.md](CODE_SIGNING.md)
- Privacy policy: [PRIVACY.md](PRIVACY.md)

## Features

- Open `.torrent` files with a button, drag and drop, `Ctrl+O`, or a double click after installation.
- When opening a `.torrent`, the app asks for a destination folder, suggests the default downloads folder, and creates a personal torrent folder inside the chosen location. Name collisions get a ` (2)`, ` (3)` suffix and so on.
- File selection inside the torrent in the same window: checkboxes, Select none and Select all, recalculated size, Download disabled when nothing is selected, and the choice is kept after restart.
- Magnet links: accepted as arguments, through a second instance, via the registered `magnet:` handler, and from the clipboard with the Paste magnet button in the toolbar and empty state or with `Ctrl+V`. Before adding, RustLoad resolves metadata with a cancellable waiting screen and then opens the usual folder and file picker.
- Pause, resume, retry, open folder, and removal with a choice to keep or delete only the personal folder of the row. When there is more than one download, the speed console shows a Pause all or Resume all button.
- Visible seeding after 100%: Seeding status, upload speed, ratio, and uploaded amount. Pause stops seeding, while the ratio limit and pause after completion show Completed.
- Download queue: the Concurrent downloads setting limits active downloads, and the rest wait in FIFO order with Queued status. Seeding and completed downloads do not take download slots.
- Queue restoration after restart: order, pauses, errors, and progress.
- Minimize to the system tray when closing the window during active downloads. The engine keeps running in the background at the same speed, and launching with a `.torrent` wakes the window. Completion notifications appear in the tray, and overall progress is mirrored on the taskbar button.
- RustLoad tray icon and custom right-click menu in the app style: a rounded card with shadow, current download speed on top, Pause downloads or Resume downloads, Open app, and Exit.
- Settings button with a gear icon: interface language, appearance theme, start with Windows (off by default), start minimized to tray, download and upload limits, concurrent downloads limit, stop seeding after ratio, pause after completion, listening port, SOCKS5 proxy, UPnP, automatic update checks at startup, and manual update checks. Network settings apply after restart. Window size and position are remembered.
- In the toolbar, the save path and Settings are on the left, while Paste magnet and the white Open .torrent buttons are on the right. The theme toggle moved into Settings.
- Russian and English interface: the language follows Windows on first launch and can be changed later in Settings.
- Automatic updates from GitHub: when a new version is available, an Update button with a hover animation appears in the toolbar. The installer is downloaded with SHA-256 verification, silently replaces files, updates the uninstall entry, and restarts RustLoad. After an update, a What's new window is shown once.
- Hardware auto-tuning for engine threads, disk threads, peer limit, and concurrent initialization based on logical CPU cores and RAM.
- DHT, trackers, local peer discovery, incoming TCP and uTP connections, UPnP, fastresume, and peer exchange.
- Light and dark themes, original vector graphics, and a set of 16 system SVG icons with Onest and IBM Plex Mono fonts.
- `RustLoad-Setup.exe` installer in the same style in Russian and English: SHA-256 check of the embedded payload, desktop and Start menu shortcuts, `.torrent` and `magnet:` associations, optional launch after installation, Uninstall Programs entry, and an uninstall script. Uninstallation removes associations and `rustload.exe` firewall rules.
- If RustLoad is already installed, the installer shows an uninstall screen. After uninstallation, it opens a feedback form if a URL is configured in the build.
- No administrator rights, accounts, telemetry, or ads.

## Screenshots

| Dark theme | Light theme |
| --- | --- |
| ![Download list, dark theme](docs/screenshots/app-dark.png) | ![Download list, light theme](docs/screenshots/app-light.png) |

| Folder and file selection, dark theme | Folder and file selection, light theme |
| --- | --- |
| ![Folder and file selection, dark theme](docs/screenshots/add-dark.png) | ![Folder and file selection, light theme](docs/screenshots/add-light.png) |

| Settings, dark theme | Settings, light theme |
| --- | --- |
| ![Settings, dark theme](docs/screenshots/settings-dark.png) | ![Settings, light theme](docs/screenshots/settings-light.png) |

| What's new after an update | Delete confirmation |
| --- | --- |
| ![What's new, dark theme](docs/screenshots/whats-new-dark.png) | ![Delete download](docs/screenshots/modal-dark.png) |

| Empty state | What's new, light theme |
| --- | --- |
| ![Empty state](docs/screenshots/empty-dark.png) | ![What's new, light theme](docs/screenshots/whats-new-light.png) |

| Installer, dark theme | Installer, light theme |
| --- | --- |
| ![Installer, dark theme](docs/screenshots/setup-dark.png) | ![Installer, light theme](docs/screenshots/setup-light.png) |

Uninstall screen when RustLoad is already installed:

![Installer: RustLoad is already installed](docs/screenshots/setup-installed-dark.png)

## Installation

1. Download `RustLoad-Setup.exe` from [Releases](../../releases).
2. Run the installer. Administrator rights are not required.
3. Choose the options you need: Open .torrent and magnet links in RustLoad, Create a desktop shortcut, Add a Start menu shortcut, Launch RustLoad after installation, and Check for updates on GitHub at startup. Update checks can be disabled later in Settings; see [PRIVACY.md](PRIVACY.md).
4. Click Install. If automatic launch is enabled, the installer opens RustLoad and closes itself. Otherwise a RustLoad is installed screen appears with a Close button.

If Windows keeps another handler for `.torrent`, the installer warns about it on the last screen. The installer language follows Windows or the saved RustLoad language.

Default installation files: `%LOCALAPPDATA%\Programs\RustLoad`. Data and logs: `%LOCALAPPDATA%\RustLoad`. Downloads: `%USERPROFILE%\Downloads\RustLoad`; the folder can be changed in the app.

The installer registers RustLoad as a regular Windows app: it creates a Start menu shortcut with an icon, the `HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\rustload.exe` key, and the `HKCU\Software\Classes\Applications\rustload.exe` entry. RustLoad can therefore be found through Start search, the Run dialog, and the Open with list. Keep Add a Start menu shortcut checked to make Start search show the app reliably.

The installer only installs into an empty folder or a folder with a previous RustLoad version. Uninstallation through `uninstall.ps1` or Uninstall Programs removes the app files, Start menu shortcut, desktop shortcut, `.torrent` and `magnet:` associations, `rustload.exe` firewall rules, and the uninstall entry. Downloads and data in `%LOCALAPPDATA%\RustLoad` are kept.

### Uninstall through the installer

Running `RustLoad-Setup.exe` when RustLoad is already installed opens the RustLoad is already installed screen with an Uninstall RustLoad button. After uninstallation, the installer tries to open a Google Form with uninstall questions. The URL is set by the `UNINSTALL_SURVEY_URL` constant in `src/install.rs`; while it is empty, no browser is opened. The form questions are prepared separately in Russian and English.

### Antivirus and signing

Until the SignPath Foundation application is approved, builds are not signed with an Authenticode certificate, so Windows Defender machine learning heuristics may flag `rustload.exe` as a trojan, for example `Trojan:Win32/Bearfoos.B!ml`. To keep the unsigned file from looking anonymous, both executables embed full version information (product name, author, description, original filename, version, and copyright) and an application manifest with `asInvoker`, long path support, and UTF-8. With current Defender signatures a new build passes reading, launching, and active downloading without blocking. If Defender flags the file anyway, verify the installer SHA-256 against the `.sha256` file; if the checksum matches, send the file to Microsoft as a false positive. Installer error 225 means Defender blocked the launch: allow the file and click Retry. For public releases, signing both executables with an Authenticode certificate is recommended: a publisher signature remains reliable protection against false positives.

### Release signing

The primary signing method is the free [SignPath Foundation](https://signpath.org/) certificate through SignPath.io for open source projects. The `.github/workflows/release.yml` workflow checks the code, builds artifacts with `scripts\build.ps1 -NoSign`, submits `RustLoad.exe` for signing, packs the signed file into `RustLoad-Setup.exe`, submits the installer for a second signature, and publishes the signed files with a checksum. Every signing request is approved manually in SignPath.

To enable signing after the application is approved, add the following to GitHub:

- secret `SIGNPATH_API_TOKEN`;
- variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`;
- optionally `SIGNPATH_APP_ARTIFACT_CONFIGURATION_SLUG` and `SIGNPATH_SETUP_ARTIFACT_CONFIGURATION_SLUG` if the artifact configurations are not named `rustload-app` and `rustload-setup`.

While these secret and variables are not set, the workflow publishes unsigned files and does not contact SignPath. Details and artifact configuration requirements: [CODE_SIGNING.md](CODE_SIGNING.md).

Local builds through `scripts\build.ps1` still support signing with a PFX or a certificate in the store:

- `RUSTLOAD_SIGN_PFX` and `RUSTLOAD_SIGN_PFX_PASSWORD`: PFX path and password.
- `RUSTLOAD_SIGN_THUMBPRINT`: certificate thumbprint in `Cert:\CurrentUser\My` (used when no PFX is set).
- `RUSTLOAD_SIGN_TIMESTAMP_URL`: timestamp server, `http://timestamp.digicert.com` by default (`none` disables timestamping).
- `RUSTLOAD_SIGNTOOL`: path to `signtool.exe` if it is not in `PATH` or Windows Kits.
- `-NoSign`: build unsigned files without calling `signtool.exe`.

## Updates

The app checks the latest GitHub release at startup (this check can be disabled in the installer or in Settings) and by the Check for updates button in Settings. If a newer version is available, an Update button appears in the toolbar: it downloads `RustLoad-Setup.exe` and the `.sha256` file, verifies the checksum, starts the installer in silent `--update` mode, replaces `rustload.exe` and `uninstall.ps1`, updates the version in the uninstall entry, and restarts the app with `--whats-new`. After restart, the What's new window is shown once with the current version section from `CHANGELOG.md` or `CHANGELOG.en.md`. Check [PRIVACY.md](PRIVACY.md) for the data sent by update checks.

The repository used for update checks is set by the `RUSTLOAD_UPDATE_REPO` environment variable at build time (in GitHub Actions it is automatically `${{ github.repository }}`). Local builds default to `ogzk910/RustLoad`.

## Tray and closing the window

If there is an active download when the window is closed, RustLoad does not exit; it hides the window in the system tray and shows a notification. The download continues in the same engine independently of window rendering. The tray icon menu shows download speed, Pause downloads or Resume downloads, Open app, and Exit. If there are no active downloads, closing the window exits the app normally.

## Performance

RustLoad is written in Rust without WebView2, Node.js, or Python. The engine and interface run in separate threads, and the engine profile is tuned to the hardware.

- While there are no downloads, the `librqbit` session, DHT, and its threads are not created: the engine starts them when the first torrent is added, so an empty window uses less memory and creates no network activity. The session starts when the folder picker appears so DHT and UPnP warm up while the user chooses a folder; cancelling stops it.
- While there are no active downloads, the engine does not wake up on a timer.
- During active downloads in a visible window, the snapshot updates 4 times per second, and the speed chart is drawn as a smooth monotonic curve in a single triangle strip. When the window is minimized, covered, or in the tray, the engine switches to 1 update per second and the chart uses a simple polyline without smoothing. The window is not redrawn in the tray.
- The peer request window remains the default `librqbit` value (128 blocks per peer). Increasing it to 192 or 256 reduced speed on real torrents, so the verified engine value is used, while the peer limit up to 192 and disk threads up to 16 follow the profile.
- Folder existence checks are rate-limited and skipped in the tray.
- The tray icon reads the state snapshot without cloning the download list.
- Horizontal logo textures are stored at 416×96 instead of 832×192, halving their video memory and exe size.
- Release builds use `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, disabled overflow checks, and `panic = "abort"`.

RustLoad does not change Windows system settings, does not install drivers, and does not require administrator rights. Download speed depends on the torrent, trackers, and network.

## Building

Requires Rust 1.100 or newer with the `x86_64-pc-windows-msvc` toolchain, Visual Studio Build Tools, and Pillow only for regenerating icons.

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

Build outputs:

- `dist\RustLoad-Setup.exe`: installer
- `dist\RustLoad.exe`: portable build without installation
- `dist\RustLoad-Setup.exe.sha256`: installer checksum

Regenerate the icon and `assets\logo.svg` from the source geometry:

```powershell
python scripts\generate_icon.py
```

End-to-end check of a real install and uninstall in the current user profile:

```powershell
cargo test --release install::tests::real_install_and_uninstall_roundtrip -- --ignored
```

The test installs the app into `%LOCALAPPDATA%\Programs\RustLoad`, changes the `.torrent` association in `HKCU`, and runs `uninstall.ps1`, so run it deliberately.

## Project layout

- `src/engine.rs`: `librqbit` engine, download queue, restore, auto profile, limits, seeding rule, file selection, and pause all.
- `src/app.rs`, `src/app_ui.rs`: app window, actions, rendering of Settings, Updates, What's new, and kittest snapshots.
- `src/i18n.rs`, `src/changelog.rs`: Russian and English languages, Windows language detection, and changelog parsing.
- `src/update.rs`, `src/startup.rs`, `src/taskbar.rs`: GitHub update checks and downloads, Windows autostart, and taskbar progress.
- `src/chrome.rs`, `src/brand.rs`, `src/icons.rs`, `src/theme.rs`: frameless window, logo, icons, and palette.
- `assets/brand/` and `assets/icons/`: vector masters for the Flow logo and system SVG icon set.
- `src/tray.rs`, `src/tray_menu.rs`: tray icon, custom rounded card menu, completion notifications, and opening links.
- `src/install.rs`, `src/payload.rs`, `src/setup_ui.rs`, `src/bin/rustload-setup.rs`: installer, silent update mode, and payload with SHA-256.
- `src/ipc.rs`: forwarding paths to a running instance with a token and protocol check.
- `scripts/build.ps1`, `scripts/generate_icon.py`: build and graphics generation.
- `tests/snapshots`: reference UI snapshots.
- `docs/BRAND.md`: logo, palette, typography, and visual decisions.
- `CODE_SIGNING.md`, `PRIVACY.md`: code signing policy and privacy policy.
- `CHANGELOG.md`, `CHANGELOG.en.md`: changelog for the What's new window.
- `docs/prompts/astra-6.3-logo.md` and `docs/prompts/astra-6.3-icons.md`: prompts for new logo and SVG icon concepts.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security issues according to [SECURITY.md](SECURITY.md).

## Support the author

If RustLoad is useful, you can support the author on [DonationAlerts](https://www.donationalerts.com/r/ogzk). The same button is at the bottom of the app window.

## License

Code is distributed under the [MIT](LICENSE) license. Onest and IBM Plex Mono fonts are distributed under the SIL Open Font License; license texts are in `assets\fonts\`.
