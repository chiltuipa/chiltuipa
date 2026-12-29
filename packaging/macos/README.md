# macOS packaging and download checks

Helpers for issue #338 ("macOS: an installer package, and the download from a browser checked on a fresh Mac").

## Files

- `entitlements.plist`: entitlements passed to `codesign` under the hardened runtime.
- `build-pkg.sh`: builds a distribution installer package (`.pkg`) from a staged folder containing `chiltuipa` (plus optional `LICENSE`, `START.txt` and `licenses/`).
  - Installs the program to `/usr/local/bin/chiltuipa` (mode `0755`).
  - Installs optional `LICENSE`, `START.txt` and `licenses/` to `/usr/local/share/doc/chiltuipa/`.
  - Uses `pkgbuild` and `productbuild` so the result can be signed with a Developer ID Installer certificate, notarised, and stapled for offline installs.
  - Supports `--dry-run` to validate inputs and print the staged tree and Apple commands on any host.
- `check-download.sh`: verifies a downloaded `.pkg`, `.tar.gz`, or plain `chiltuipa` binary on macOS.
  - For `.pkg`: runs `pkgutil --check-signature`, `xcrun stapler validate`, and `spctl --assess --type install --verbose=4`.
  - For `.tar.gz` and plain binary: runs `codesign --verify --strict`, checks notarisation, runs `spctl --assess --type install --verbose=4`, and runs `--version`.
  - Pass `--simulate-quarantine` to add `com.apple.quarantine` before assessing (and remove it on exit).
  - Supports `--dry-run` to validate arguments and print commands without macOS tools.

## Usage

Build a package on macOS:

```sh
packaging/macos/build-pkg.sh \
  --src out \
  --version 0.5.0 \
  --out chiltuipa-macos-arm64.pkg \
  --sign "Developer ID Installer: ..."
```

Check a release file downloaded in a browser on a fresh Mac:

```sh
packaging/macos/check-download.sh --pkg ~/Downloads/chiltuipa-macos-arm64.pkg
packaging/macos/check-download.sh --tarball ~/Downloads/chiltuipa-0.5.0-macos-arm64.tar.gz
```

## Release workflow

`.github/workflows/mac-sign.yml` builds an unsigned `.pkg` during rehearsal runs to check packaging. On a tagged release, signing, notarising, stapling, and checking the `.pkg` run when the optional secret `MACOS_INSTALLER_SIGN_IDENTITY` is set in the `release` environment (alongside the six existing `MACOS_*` secrets).

## Still needs macOS hardware

- Building, signing, notarising, and stapling a real `.pkg` on macOS.
- Installing and launching the stapled `.pkg` with the network off.
- Downloading the signed release file with a browser on a fresh Mac and confirming it starts without a warning.
