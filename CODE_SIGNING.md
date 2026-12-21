# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

RustLoad release artifacts are built on GitHub-hosted runners from the source code in this repository. Once the project is accepted into the SignPath Foundation open source program, every release is signed through SignPath after a manual approval. Until then, release artifacts are published unsigned.

## Signed artifacts

- `RustLoad-windows-x64.exe`: the portable Windows application.
- `RustLoad-Setup-windows-x64.exe`: the Windows installer, which embeds the signed `RustLoad-windows-x64.exe`.
- `RustLoad-Setup-windows-x64.exe.sha256`: the SHA-256 checksum of the signed Windows installer.
- `RustLoad-linux-x64.tar.gz` and `RustLoad-linux-x64.tar.gz.sha256`: the Linux x64 archive and its checksum.
- `RustLoad-macos-universal.zip` and `RustLoad-macos-universal.zip.sha256`: the macOS universal app bundle and its checksum. The macOS bundle has an ad-hoc signature only and is not notarized.

Signed Windows files show `SignPath Foundation` as the publisher in the Windows Authenticode signature.

## Team roles

The project is maintained by a single maintainer:

- Authors and maintainers: [@ogzk910](https://github.com/ogzk910)
- Reviewers: [@ogzk910](https://github.com/ogzk910)
- Approvers: [@ogzk910](https://github.com/ogzk910)

Pull requests from outside contributors are reviewed before merge. Every SignPath signing request is approved manually by a maintainer. All team members use multi-factor authentication for GitHub and SignPath.

## Build and signing process

- Source: the public RustLoad repository on GitHub, tags `v*`.
- CI: `.github/workflows/release.yml` runs on GitHub-hosted `windows-latest` runners. It runs `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --all-targets` before signing.
- Build: `scripts/build.ps1 -NoSign` builds `rustload.exe` and `rustload-setup.exe` from the checked-in source and links them into unsigned artifacts.
- Signing: `RustLoad-windows-x64.exe` is uploaded as a GitHub Actions artifact and signed by SignPath. The signed application is packed into `RustLoad-Setup-windows-x64.exe`, which is uploaded and signed by SignPath as a second request. The signed application, signed installer, and checksum are then attached to the GitHub Release together with the Linux and macOS archives and their checksums.
- SignPath artifact configurations enforce the PE metadata set by `build.rs`: product name `RustLoad` and the same product version on both executables.
- If SignPath is not configured yet, the workflow publishes unsigned artifacts and does not call SignPath.

SignPath names used in the workflow (repository variables in parentheses):

- Signing policy: `release-signing` (`SIGNPATH_SIGNING_POLICY_SLUG`)
- Application artifact configuration: `rustload-app` (`SIGNPATH_APP_ARTIFACT_CONFIGURATION_SLUG`, optional)
- Installer artifact configuration: `rustload-setup` (`SIGNPATH_SETUP_ARTIFACT_CONFIGURATION_SLUG`, optional)
- Project and organization identifiers: `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_ORGANIZATION_ID`

The API token is stored only in the `SIGNPATH_API_TOKEN` repository secret.

## Local signing

Local builds through `scripts\build.ps1` can sign with a PFX or a certificate in the Windows store. Pass `-NoSign` to skip signing completely.

- `RUSTLOAD_SIGN_PFX` and `RUSTLOAD_SIGN_PFX_PASSWORD`: PFX path and password.
- `RUSTLOAD_SIGN_THUMBPRINT`: certificate thumbprint in `Cert:\CurrentUser\My` (used when no PFX is set).
- `RUSTLOAD_SIGN_TIMESTAMP_URL`: timestamp server, `http://timestamp.digicert.com` by default (`none` disables timestamping).
- `RUSTLOAD_SIGNTOOL`: path to `signtool.exe` if it is not in `PATH` or Windows Kits.

A self-signed certificate is suitable only for checking the pipeline and must not be used for public releases.

## Privacy policy

See [PRIVACY.md](PRIVACY.md).

RustLoad has no accounts, telemetry, analytics, or advertising. The only automatic network request unrelated to torrent traffic is the update check to the GitHub API. It can be disabled during installation or later in Settings.

## Reporting a problem

If you believe a signed RustLoad build violates this policy, contact [support@signpath.io](mailto:support@signpath.io) and open an issue in this repository.
