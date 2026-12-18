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
4. Every release is published as a normal release (never marked pre-release), and set as the latest. Versions starting `0.` say "Early Access" in the title and notes instead. This matters: the app's updater reads `releases/latest/download/latest.json`, and GitHub's "latest" address skips pre-releases and answers 404. The publish job checks that address after publishing and fails if it doesn't answer.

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

## Phone test builds

`.github/workflows/mobile-release.yml` builds the Android and iOS apps and sends test builds to **Google Play (internal testing track)** and **TestFlight**. It runs straight after each desktop release (the release workflow calls it), and by hand (**Actions → Phone store builds → Run workflow**). Publishing to the public stores is **not** automated: that is a separate, manual step.

Each store checks its own secrets first. If they are missing, that store is skipped with a notice, and the other store still runs. Nothing is uploaded until the secrets exist.

`release.yml` calls it after publishing, because GitHub does not start other workflows from releases made with the built-in token.

### Secrets to add (Settings › Secrets and variables › Actions)

| Name | Kind | Needed for |
| --- | --- | --- |
| `ANDROID_KEYSTORE_BASE64` | secret | Google Play. The upload key file (`.jks`), base64 encoded (see below). |
| `ANDROID_KEYSTORE_PASSWORD` | secret | Google Play. The upload key store's password. |
| `ANDROID_KEY_ALIAS` | secret | Google Play. The key's alias inside the file. |
| `ANDROID_KEY_PASSWORD` | secret | Google Play. The key's password. |
| `PLAY_SERVICE_ACCOUNT_JSON` | secret | Google Play. The service account's JSON key file, as text. |
| `APPLE_API_ISSUER` | secret | TestFlight. The App Store Connect issuer ID. (Also used by the Mac notarisation step.) |
| `APPLE_API_KEY` | secret | TestFlight. The App Store Connect key ID. (Also used by the Mac notarisation step.) |
| `APPLE_API_KEY_P8` | secret | TestFlight. The contents of the `.p8` key file. (Also used by the Mac notarisation step.) |
| `APPLE_TEAM_ID` | secret | TestFlight. The 10-character Apple Developer team ID. |

The desktop release passes only these nine secrets to the phone workflow (not every secret), so a new store secret must also be added to the `phones` job in `release.yml`. A pre-release version such as `0.3.0-beta.1` gets the same Android version code as `0.3.0`.

### What Shy sets up in Google Play Console

1. **Create the app** with the package name `com.tuvima.onyxstudio`. Play only accepts a first upload into an app that already exists.
2. **Upload the first bundle by hand** (Testing › Internal testing › Create release). Play needs this once before any automatic upload is accepted.
3. **Create the upload key**, then keep the file safe. On a computer with Java installed, run `keytool -genkeypair -v -keystore upload-key.jks -alias onyx-upload -keyalg RSA -keysize 2048 -validity 10000`. Then base64 encode it for the secret (for example `base64 -w0 upload-key.jks` on Linux). Losing this key means asking Google for a reset.
4. **Create a service account** (Google Cloud project linked to Play Console, role: release manager for this app). Download its JSON key and paste the whole file into `PLAY_SERVICE_ACCOUNT_JSON`.

Google Play's **internal testing** track is limited to a short list of testers who must be added in Play Console. Nothing reaches the public.

### What Shy sets up in App Store Connect

1. **Create the app record** with the bundle ID `com.tuvima.onyxstudio`.
2. **Create an App Store Connect API key** (Users and Access › Integrations › App Store Connect API) with the **App Manager** role. Download the `.p8` file once only, because Apple does not show it again. Copy the **Key ID** into `APPLE_API_KEY`, the **Issuer ID** into `APPLE_API_ISSUER`, and the file's contents into `APPLE_API_KEY_P8`.
3. **Copy the Team ID** from the Apple Developer membership page into `APPLE_TEAM_ID`.
4. TestFlight testers are added in App Store Connect. Builds appear there after Apple finishes processing them (usually minutes, sometimes longer).

**Not yet verified:** the iOS build step has not been run on a Mac. Automatic signing with an API key on a fresh build machine is the part most likely to need adjusting after the first run. The workflow prints the failing step's log in the Actions tab.

### Version numbers

- **Android:** the version code is computed from the app version: major × 10000 + minor × 100 + patch (so 0.2.1 becomes 201). Google needs a higher number on every upload, so raise the app version before each store build.
- **iOS:** each build adds the workflow run number, so TestFlight always gets a new build number.
