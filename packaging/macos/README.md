# macOS packaging and download checks

Helpers for issue #338 ("macOS: an installer package, and the download from a browser checked on a fresh Mac").

## Files

- `entitlements.plist`: entitlements passed to `codesign` under the hardened runtime.
- `build-pkg.sh`: builds a distribution installer package (`.pkg`) from a staged folder containing `chiltuipa` (plus optional `LICENSE` and `licenses/`).
  - Sets `umask 022` and explicit modes (`0755` for directories and `bin/chiltuipa`, `0644` for docs and license files) so installs work under any caller umask.
  - Installs the program to `/usr/local/bin/chiltuipa` and optional `LICENSE` and `licenses/` to `/usr/local/share/doc/chiltuipa/`.
  - Requires non-empty `licenses/THIRD-PARTY-LICENSES.txt` when signing (`--sign` or `MACOS_INSTALLER_SIGN_IDENTITY`).
  - Uses `pkgbuild` and `productbuild` so the result can be signed with a Developer ID Installer certificate, notarised, and stapled for offline installs.
  - Supports `--dry-run` to validate inputs and print the staged tree (with modes) and Apple commands on any host.
- `check-download.sh`: verifies a downloaded `.pkg`, `.tar.gz`, or plain `chiltuipa` binary on macOS.
  - For `.pkg`: runs `pkgutil --check-signature`, `xcrun stapler validate`, and `spctl --assess --type install --verbose=4`.
  - For `.tar.gz`: reads `com.apple.quarantine` from the archive (refuses to report `OK` if absent unless `--simulate-quarantine` is passed), applies that mark to the unpacked binary before checking `codesign --verify --strict`, notarisation, `spctl --assess --type install --verbose=4`, and `--version`.
  - For a plain binary: runs `codesign --verify --strict`, checks notarisation, runs `spctl --assess --type install --verbose=4`, and runs `--version`.
  - Supports `--dry-run` to validate arguments and print commands without macOS tools.

## Usage

Build a package on macOS:

```sh
packaging/macos/build-pkg.sh \
  --src out \
  --version 0.5.1 \
  --out chiltuipa-macos-arm64.pkg \
  --sign "Developer ID Installer: ..."
```

Check a release file downloaded in a browser on a fresh Mac:

```sh
packaging/macos/check-download.sh --pkg ~/Downloads/chiltuipa-macos-arm64.pkg
packaging/macos/check-download.sh --tarball ~/Downloads/chiltuipa-0.5.1-macos-arm64.tar.gz
```

## Release workflow

`.github/workflows/mac-sign.yml` generates `licenses/THIRD-PARTY-LICENSES.txt` in `build` and runs `tools/tests/macos-pkg/test.sh`. The `sign` job checks out the scripts directly from the same commit (`persist-credentials: false`) rather than executing anything from the build artifact. Rehearsal runs build an unsigned `.pkg` and verify its payload modes. On a tagged release, signing, notarising, stapling, and checking the `.pkg` run in a separate step (without `MACOS_CERT_P12_BASE64` or `MACOS_CERT_PASSWORD`) when the optional secret `MACOS_INSTALLER_SIGN_IDENTITY` is set in the `release` environment.

When setting `MACOS_INSTALLER_SIGN_IDENTITY`, `MACOS_CERT_P12_BASE64` must also contain the Developer ID Installer certificate with its private key, otherwise `productbuild` will fail to sign on a tag.

## Still needs macOS hardware

- Building, signing, notarising, and stapling a real `.pkg` on macOS.
- Installing and launching the stapled `.pkg` with the network off.
- Downloading the signed release file with a browser on a fresh Mac and confirming it starts without a warning.
