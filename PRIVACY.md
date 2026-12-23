# Privacy policy

RustLoad is a local Windows torrent client. It has no user accounts, telemetry, analytics, or advertising, and it does not sell or share personal data.

## Data stored on your computer

RustLoad stores its settings and state locally in its data folder:

- Windows: `%LOCALAPPDATA%\RustLoad`
- macOS: `~/Library/Application Support/RustLoad`
- Linux: `$XDG_DATA_HOME/RustLoad` or `~/.local/share/RustLoad`

The folder contains:

- `config.json`: language, theme, speed limits, queue limit, network settings, security settings, window placement, and update check preference.
- `state.json` and the `torrents` folder: the list of added torrents, selected files, pause state, and cached `.torrent` metadata needed to restore downloads.
- `rustload.log`: a local diagnostic log.
- `updates`: update installers downloaded at your request.
- `session`, `dht.json`, and `ipc.port`: local engine session data.

If Start at login is enabled, RustLoad creates a local autostart entry: a registry value on Windows, a LaunchAgent plist in `~/Library/LaunchAgents` on macOS, or a desktop entry in `~/.config/autostart` on Linux. Disabling the setting removes it.

Downloads are saved to the download folder you choose. Nothing from these local files is uploaded by RustLoad.

## Security checks

The post-download file check is off by default and can be enabled in the Security section of Settings (`Check files after completion`). When enabled, it works locally and does not send data anywhere:

- SHA-256 checksums are computed locally for downloaded files when the download finishes. They are shown in the app and copied to the clipboard only when you click the copy button.
- The Microsoft Defender scan on Windows runs the local `MpCmdRun.exe` tool on the downloaded folder. RustLoad does not send file names, hashes, or scan results over the network.

The setting is stored in `config.json`. RustLoad does not block or remove files from a torrent.

## Network connections

### BitTorrent traffic

When you add a torrent or magnet link, RustLoad connects to trackers, DHT nodes, and peers to download and seed the selected files. This traffic is part of the BitTorrent protocol: peers and trackers can see your IP address and the torrent info hash, and trackers receive standard client request information. This network activity is started by you when you add a torrent and stops for a torrent when you pause or remove it. You can disable UPnP and configure a SOCKS5 proxy in Settings. Third-party trackers and peers operate under their own privacy policies.

### Update checks

In the Windows build, RustLoad can check GitHub for a new release at startup. The request is an HTTPS `GET` to `https://api.github.com/repos/<repository>/releases/latest` (the default repository is `ogzk910/RustLoad`; release builds use the repository the build came from). The request includes standard HTTP data such as your IP address, the `RustLoad/<version>` user agent, and the time of the request. No account identifiers, download list, file names, or torrent metadata are sent.

Automatic update checks at startup can be disabled during installation or later in Settings: open Settings, then turn off `Check for updates at startup`. The manual `Check for updates` button always remains available.

When you click `Update`, RustLoad downloads `RustLoad-Setup-windows-x64.exe` and its SHA-256 checksum from the GitHub release and verifies the checksum before starting the installer. GitHub receives standard request data for this download as well.

In macOS and Linux builds, RustLoad does not check for updates automatically. The updates section in Settings opens the GitHub releases page in your default browser when you click Open releases; the resulting request is handled by GitHub and your browser.

### Uninstallation feedback

Uninstallation removes the app files, shortcuts, associations, firewall rules, and uninstall entry as described in the README. If the build configures an uninstall survey URL, the uninstaller opens that feedback form in your default browser after uninstallation. The form is hosted by a third party (Google Forms) and is subject to its own privacy policy; opening it is handled by your browser.

### External links

Clicking the support link in the app or README opens DonationAlerts in your default browser. The site is operated by a third party under its own privacy policy.

## Third-party services

- GitHub (API and release downloads): https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement
- BitTorrent trackers and peers: operated by third parties and subject to their own policies.

Fonts and icons are bundled with the application and are not loaded from remote servers.

## Changes and contact

This policy may be updated together with the application; the current version is kept in this repository. Questions and reports can be sent through the GitHub issues of the project or the contact details in [SECURITY.md](SECURITY.md).
