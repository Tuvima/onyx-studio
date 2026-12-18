# Releasing Onyx Studio

Releases are automatic. `.github/workflows/release.yml` runs on every push to `main` and publishes a release whenever the app version is new.

## Making a release

1. In a branch, raise the version:
   ```
   pnpm release patch     # 0.1.0 -> 0.1.1, for fixes
   pnpm release minor     # 0.1.0 -> 0.2.0, for new features
   pnpm release 1.0.0     # or an exact version
   ```
   This sets the same version in `src-tauri/tauri.conf.json`, `package.json` and `Cargo.toml` (and `Cargo.lock`).
2. Open a pull request with that change (it can be part of a bigger one). Checks and test installers run as usual.
3. **Merge it.** That's all. The release workflow then:
   - checks the three version files agree and that `v<version>` isn't released yet (any other push to `main` stops here and releases nothing)
   - creates a hidden draft release `v<version>` with the install notes and a list of the merged pull requests
   - builds the installers on Windows (x64), Linux (x64) and macOS (Apple silicon and Intel) and attaches them
   - publishes the release, only if every installer built. If any build fails, the draft stays hidden: fix the problem, then re-run the failed jobs from the Actions tab, or delete the draft and merge a fix
4. Versions starting `0.` are marked **pre-release** (early access). From `1.0.0` they are normal releases.

You can also start the workflow by hand: **Actions → Release → Run workflow** on `main`. It does the same version check, so it only releases a version that isn't released yet.

## Things to know

- Until the signing settings below are added, the installers are **not code-signed**: Windows shows a SmartScreen warning ("Windows protected your PC") and macOS Gatekeeper blocks the first open. The release notes say which installers are signed and how to get past the warnings.
- Windows installs are **per user** (no administrator password). The first-run web component is downloaded on demand if the PC lacks it.
- Each build downloads the pinned version of uv (see `scripts/fetch-uv.mjs`) and checks its SHA-256 before bundling it. To change the uv version, edit `UV_VERSION` in that script and the version note in `THIRD-PARTY-NOTICES.md`.
- To try a build on your own Linux machine: `pnpm fetch-uv x86_64-unknown-linux-gnu` then `pnpm tauri build --bundles deb,appimage`.

## App updates and signing

The app checks for updates itself (Settings › General, on by default; once a day). The Windows installer, the AppImage and both Mac builds update in place; the `.deb` shows a "Download" link instead. The update file `latest.json` and each installer's `.sig` are made by the release workflow, signed with the project's updater key. The publish step refuses to go public without `latest.json` and a signed entry for Windows, Linux and both Macs.

### Repository settings to add (Settings › Secrets and variables › Actions)

| Name | Kind | Needed for |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | secret | **Required.** The updater private key (the file's contents). Releases fail without it. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | secret | **Required.** The key's password. |
| `APPLE_CERTIFICATE` | secret | Mac signing: base64 of the "Developer ID Application" `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | secret | Mac signing |
| `APPLE_SIGNING_IDENTITY` | secret | Mac signing, e.g. `Developer ID Application: Name (TEAMID)` |
| `APPLE_API_ISSUER` | secret | Mac notarisation (App Store Connect API issuer ID) |
| `APPLE_API_KEY` | secret | Mac notarisation (the key ID) |
| `APPLE_API_KEY_P8` | secret | Mac notarisation (the contents of the `.p8` key file) |
| `SIGNPATH_ENABLED` | variable | Set to `true` to sign Windows through SignPath. Leave unset until SignPath approves the project. |
| `SIGNPATH_API_TOKEN` | secret | SignPath |
| `SIGNPATH_ORGANIZATION_ID` | variable | SignPath |
| `SIGNPATH_PROJECT_SLUG` | variable | SignPath |
| `SIGNPATH_SIGNING_POLICY_SLUG` | variable | SignPath |

Without the Apple secrets the Mac builds still succeed, unsigned, and the release notes say so. With them the build signs and notarises, then checks the app inside the `.dmg` (`codesign`, `spctl`, `stapler`). SignPath's artifact configuration must accept a zip containing the `.exe`. The policy page SignPath requires is [CODE_SIGNING.md](../CODE_SIGNING.md).

The public half of the updater key is in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Replacing the key means every installed copy must be reinstalled by hand once, so keep the private key safe.
