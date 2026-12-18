# Architecture contract

Locked by the planner for the MVP build. Every work packet follows this; a packet that needs to change it stops and writes the need under "Spec questions" in its notes instead.

## Repo layout

```
Cargo.toml                 workspace: crates/core, src-tauri
crates/core/               onyx-core: all logic, no Tauri dependency, fully unit-tested
  src/lib.rs               re-exports modules below
  src/error.rs             OnyxError (thiserror) + Result alias; every error has a plain-English `message()` and a `fix` hint
  src/paths.rs             app data dir, default locations, Locations { app, basalt, models }
  src/store.rs             JSON settings/state store (atomic write: tmp + rename) in <data>/config/
  src/hardware.rs          P1   src/release.rs  P2   src/runtime.rs  P3   src/media.rs P13
  src/catalog.rs           P5   src/download.rs P6   src/plan.rs     P7   src/recommend.rs P7
  src/autoconfig.rs        P8   src/server.rs   P8   src/power.rs    P8 (idle, start with OS, hours)
  src/chats.rs             P10  (conversations + projects, provider-neutral JSON)
  src/providers/           P15  (secrets.rs via `keyring`, openai.rs, anthropic.rs, gemini.rs, compat.rs)
  src/remote.rs            P14  (Onyx API over the network, pairing)
  src/tools.rs             P33  (built-in tools, path containment, approvals)
  src/connect.rs           P35  (Connect an app: address, settings to copy, safe write with backup)
  catalog/catalog.json     Onyx picks (also fetched from GitHub raw at start)
src-tauri/                 onyx-studio: thin Tauri shell
  src/main.rs, lib.rs      builder, tray, single instance, plugins
  src/commands.rs          #[tauri::command] wrappers: each calls exactly one core function
  src/events.rs            progress events emitted to the UI
  tauri.conf.json, capabilities/, icons/
src/                       React 19 + TypeScript + Vite + Tailwind CSS v4
  lib/api/                 THE ONLY code that imports @tauri-apps/*. Exposes typed functions + event subscriptions
  lib/api/types.ts         TypeScript mirror of the core's serde types (camelCase)
  components/              shared UI (Button, Card, Badge, Switch, Progress, Sidebar, ModelPicker…)
  app/setup|chat|projects|models|settings|dashboard|connect/   one folder per screen area
  styles/tokens.css        brand tokens from docs/BRAND.md as CSS variables
```

## Rules

- **Onyx API.** Screens call only `src/lib/api`. An ESLint `no-restricted-imports` rule forbids `@tauri-apps/*` outside `src/lib/api`. Each API function maps to one Tauri command named in snake_case (`get_hardware_report` ↔ `getHardwareReport`). Later the same calls go over HTTP for clients (P14).
- **Serde:** all types crossing the boundary derive `Serialize, Deserialize` with `#[serde(rename_all = "camelCase")]`. Enums use `#[serde(rename_all = "kebab-case")]` or tagged `{ "kind": … }`.
- **Errors:** commands return `Result<T, ApiError>` where `ApiError { code, message, fix }` serialises to the UI. `message` is plain English. No panics in core except tests.
- **Async:** tokio. Long jobs (install, download) take a progress callback `Fn(Progress)`; the Tauri shell forwards it as an event `onyx://progress` with `{ job, stage, done, total, message }`.
- **Network allowlist** (CLAUDE.md): api.github.com/github.com/objects.githubusercontent.com (Basalt releases, Onyx catalog), huggingface.co and its CDN, PyPI via uv, FFmpeg download, 127.0.0.1 Basalt, user-connected cloud providers. `reqwest` with rustls only.
- **Security rules** (from the 2026-12-17 independent review):
  - *Files in chats:* a chat only refers to files as `attachments/<chat id>/<name>` (no `..`, `\`, `:`, leading `/`). `chats::save_chat` refuses anything else and keeps the stored files of existing messages; `file_part` reads only inside the canonical chats folder.
  - *Pairing:* the 6-digit code is never sent. The new device sends `hex(HMAC-SHA256(code, fingerprint it saw))` (`remote::pairing_proof`); the host checks it against its own fingerprint in constant time, so a machine relaying in the middle can't pair. Three wrong proofs cancel the pending code. If the host announced a fingerprint on the network (mDNS `fp`), the client refuses on mismatch.
  - *Open event streams* re-check every 5 s (and before each event) that the device is still paired and inside its hours; a removed device loses its stream.
  - *Cloud models:* paired devices can't use this PC's cloud models (paid, owner's keys) unless the host setting `allow_devices_cloud` (Settings > Devices, off by default) is on. `remote::check_device_send` and `devices_list_or_empty` are the gate used by `dispatch`.
  - *Pinned downloads:* uv is checked against SHA-256 values pinned in `runtime::UV_SHA256` and `scripts/fetch-uv.mjs` (a test keeps them equal); uv is found only in the bundled sidecar or `<app data>/tools/`, never on PATH. FFmpeg is one dated BtbN `autobuild` tag downloaded by direct address and checked against the size and SHA-256 pinned in `media.rs`. Only FFmpeg library names (`av*`, `sw*`, `postproc*`, `.dll`) are unpacked.
  - *Moving models:* the new folder is created first, both paths are canonicalized, and the move is refused if they are the same or nested; sources are deleted only after every copy matches its recorded size. The Basalt folder choice is kept (`paths::set_models_location`).
  - *Downloads:* a finished file of the right size is hashed once and recorded in `downloads.json` (`verified`); a file that fails is replaced.
  - *Basalt API key file:* removed on Basalt's first health answer (any state) and if starting fails; an old file is deleted before the new one is written with mode 0600.
  - *Events on a client:* only names starting with `onyx://` are re-emitted to the screens.
  - *Tools (P33):* off until turned on in Settings > Tools and per chat. `read_file` / `list_folder` see only folders the person added: a path must be absolute, hold no `..` and sit inside a folder as plain text **before any disk access**; then it is resolved (symlinks, Windows junctions) and checked again. Every call shows a card and nothing runs before the answer; a refusal reaches the model as "The person declined."; 8 calls per reply, 10 s per call. No write, delete, network or shell tool exists. Tool settings and folders can be changed only on the PC (`save_tool_settings` is not dispatched to devices and not on the phone shell); a paired phone only answers cards. The tools offered to the model come from the PC's own settings (`ChatOptions.tools` is `serde(skip)`).
  - *Python sandbox (P42):* `run_python` is a tool like the others (Settings > Tools, per chat, a card, 8 calls per reply) with extra rules enforced in core: the card shows the whole code and is asked **every time** (`Approvals::answer` refuses "Always allow" for it and `is_always` ignores it; the card stays open for a real answer), and every card closes itself after 5 minutes (`CARD_EXPIRY`). The code runs in Pyodide inside a fresh Web Worker on the screen that pressed "Allow once" (a paired phone runs it on the phone): `SandboxHost` (core) emits `onyx://sandbox-run`, that screen runs it and calls `sandbox_result`; core waits at most 120 s so a closed screen can't hang the reply. In the worker, before any person's code: the app's own `/pyodide/` files are read through a GET-only same-folder `fetch`, then `fetch`, `XMLHttpRequest`, `WebSocket`, `WebTransport`, `EventSource`, `importScripts`, `Worker`, `SharedWorker`, `BroadcastChannel`, `caches`, `indexedDB` and the global `postMessage` are replaced with non-configurable throwing stubs; `micropip` and `pyodide.http` are removed; the CSP's `connect-src` is unchanged. Limits: 30 s wall clock once the code starts (worker terminated, every run gets a fresh worker), output 16 KB (cut in the worker, on the screen and again in core), at most 4 PNG figures, at most 10 output files / 20 MB offered as downloads (kept on the screen, never written to disk), a picked folder (set only on the PC, `set_sandbox_folder` is host-only) is copied in read-only up to 50 MB / 500 files / 4 levels, links skipped, and only while a run waits for its files. Memory: the browser engine gives no hard cap for a worker; what is enforced is the 30 s kill, one fresh worker per run, the input and output caps, and the engine's own WebAssembly ceiling. Packages: only `PACKAGES` (numpy, pandas, matplotlib and their dependencies), bundled by `scripts/fetch-pyodide.mjs` with pinned SHA-256s.
  - *Connect an app (P35):* "Write it for me" only for an app with a documented settings file; an existing file is replaced only on an explicit second confirmation, after a checked copy is saved beside it.
  - *Manage this PC (P40):* what a paired device may do is decided in one place, `onyx_core::manage`: `DEVICE_COMMANDS` (anyone paired), `ADMIN_COMMANDS` (settings, models download/delete/use, engine start/stop/update, devices list/remove, bench) and `HOST_ONLY_COMMANDS` (never from a device). `RemoteHost` checks the list **before** the command reaches the app: an admin command from a device whose "Can manage this PC" mark is off (the default for every new device) gets `manage-refused`; a host-only one gets `host-only`. The mark is saved with the device (`devices.json`, `canManage`), changed only by `RemoteHost::set_device_manage` (the PC's own Settings, or the owner's `onyx devices manage`), dies with the device and is not carried to a new pairing. A test in `commands.rs` reads the `dispatch` arms and fails if one is in none of the lists.
  - *Local control channel (P40/P41):* plain HTTP on `127.0.0.1` only (a free port, bind to anything else is refused), every request needs the owner's token (`Authorization: Bearer`, compared in constant time). The token is made fresh at each start and saved with the port in `<app data>/config/control/` (0600 on Linux and Mac; on Windows the user's own profile). It answers with `OwnerDispatcher`: what a managing device can do plus `set_device_manage` and `start_pairing`. The CLI deletes nothing the screens can't.
  - *One host per data folder:* `config/host.lock` (an operating-system file lock, released even if the program crashes) is taken by server mode (a second `--server` is refused with a plain message) and by the app (an app that finds server mode running doesn't start sharing or the control channel).
- **Never** require admin rights, never write outside the chosen locations and the app data dir, never log secrets.
- **Testing:** core logic is unit-tested with fixtures in `crates/core/tests/fixtures/` (no network in tests; use `wiremock` or local files). UI uses Vitest + Testing Library for logic and key components.
- **Dependencies:** MIT-compatible licences only; add each to THIRD-PARTY-NOTICES.md.
- **Look:** follow docs/BRAND.md and the locked mockups in docs/SPEC-screens/. Inter (bundled from assets/fonts), dark stone greys, one ember accent `#ff7900` with dark text. Layouts work down to 390 px.

## Data locations

`paths::default_locations()`:
- app data: on a fresh Windows install where the install folder is writable, `<install folder>\data` (with `<install folder>\basalt` and `\models` as the other defaults). Otherwise, and for any install that already has `config/locations.json` there, `directories::ProjectDirs::from("com", "Tuvima", "Onyx Studio")` data_local_dir (Windows `%LOCALAPPDATA%\Tuvima\Onyx Studio\data`). Holds `config/`, `logs/`, `chats/`. `paths::layout()` decides (P27); `config/uninstall.ini` lists the three folders for the uninstaller, and `<models>/.onyx-models.txt` lists the downloaded model files.
- basalt: `<app data>/basalt/<version>/` (one folder per version, `current.json` names the active one).
- models: user-chosen; default the fastest, roomiest drive's `Onyx Studio Models` folder (from P1 drive info), else `<app data>/models`.

## Commands by packet (names fixed now so screens can be stubbed)

| Packet | Commands |
| --- | --- |
| P0 | `get_app_info` |
| P1 | `get_hardware_report`, `list_drives` |
| P2/P3 | `install_basalt` (progress), `get_install_status`, `run_doctor` |
| P13 | `install_ffmpeg` (progress), `get_ffmpeg_status` |
| P4 | `get_setup_state`, `save_setup_state`, `set_locations` |
| P5 | `get_catalog`, `inspect_link` (HF URL), `set_hf_token`, `clear_hf_token`, `get_sources`, `set_sources` |
| P6 | `start_download`, `pause_download`, `cancel_download`, `list_downloads`, `list_local_models`, `delete_model`, `move_models_folder` |
| P7 | `get_fit` (model id), `recommend` (goals) |
| P8 | `start_server`, `stop_server`, `get_server_status`, `get_server_log`, `get_settings`, `save_settings`, `preview_settings` (memory plan), `get_basalt_config`, `get_power_settings`, `save_power_settings` |
| P9 | `get_metrics` |
| P10 | `list_projects`, `save_project`, `delete_project`, `list_chats`, `get_chat`, `save_chat`, `delete_chat`, `send_message` (streams events `onyx://chat` with `{ chatId, delta, done, stats }`) , `stop_generation` |
| P15 | `list_providers`, `connect_provider` (key goes to OS store), `disconnect_provider`, `list_cloud_models` |
| P33 | `get_tool_settings`, `save_tool_settings` (PC only), `answer_tool_call` (also from a paired phone through `remote_call`) |
| P34 | `list_mcp_servers`, `add_mcp_server`, `remove_mcp_server`, `set_mcp_enabled`, `set_mcp_tool_policy`, `check_mcp_server`, `preview_mcp_import` (PC only, not on phones); `get_mcp_summary` (readable through `remote_call`). MCP calls use the P33 approval card. |
| P36 | `get_answer_format` (readable through `remote_call`), `save_answer_format` (PC only), `compare_message` (also from a paired phone) |
| P35 | `get_connect_info`, `write_connect_config` (PC only) |
| P40 | `set_device_manage` (PC only, never from a device), `get_server_autostart`, `set_server_autostart`, `get_onyx_command`, `set_onyx_command` (PC only); `save_settings`, `delete_model`, `check_basalt_update`, `update_basalt`, `rollback_basalt`, `list_devices`, `remove_device`, `start_bench`, `cancel_bench` also through `remote_call`, for a device marked "Can manage this PC" |
| P14 | `get_role`, `set_role`, `start_pairing`, `pair_with_host` (address, code, device name, optional announced fingerprint), `list_devices`, `remove_device`, `find_hosts`, `set_devices_cloud` |

## Phone apps (P25 part 1)

Android and iOS apps are **clients only**: the AI runs on the paired host PC (or in a cloud model with the person's own key). They are built from the same crates and screens.

- **Client-only build.** `src-tauri/build.rs` sets the cfg `client_only` for Android and iOS (and when `ONYX_CLIENT_ONLY=1`, so the phone code can be checked and tested on a desktop). Under it the shell has a different entry point (`src-tauri/src/mobile.rs`) and registers only client commands: chats and projects, cloud providers, `get_role` (always client), pairing (`pair_with_host`, `pair_with_qr`, `find_hosts`), `remote_call`, `remote_events`, and the setup-state pair. Everything host-only (hardware report, Basalt install and updates, server, downloads, locations, power, speed test, sharing, devices, tray, autostart, updater, single instance, folder dialogs, the uv sidecar) is not compiled. Tauri's `tauri.android.conf.json` and `tauri.ios.conf.json` remove `externalBin` and updater artifacts on phones.
- **Screens.** `isMobile()` in `src/lib/api` tells the screens they are on a phone. The phone shows Connect, Chat, Models and Settings (no Dashboard, no Basalt install); a phone has no hardware report, so the API synthesises a client one.
- **Secure store.** `onyx_core::secrets::KeyringStore` is the same name everywhere: the operating system store on desktop, the iOS Keychain (keyring crate) on iOS, and the Android Keystore through `android-native-keyring-store` on Android (needs no Kotlin code: Tauri sets up the Android context it uses).
- **Data folder.** Phones have no `ProjectDirs`; the shell calls `paths::set_data_dir_override` with the app's private folder at start.
- **Finding the PC.** The same mDNS service `_onyxstudio._tcp`. iOS: `NSLocalNetworkUsageDescription`, `NSBonjourServices` and the camera text live in `src-tauri/Info.ios.plist` (merged into the Xcode project). Android: `MainActivity` holds a Wi-Fi multicast lock while the app is open; the manifest asks for `ACCESS_WIFI_STATE` and `CHANGE_WIFI_MULTICAST_STATE`; backup is off so Keystore-encrypted data is never restored without its key.
- **QR pairing.** The host's pairing info carries `uri` and `qrSvg`: `onyx://pair?host=<lan ip>&port=47600&fp=<sha256>&code=<6 digits>` (`crates/core/src/pairqr.rs`). The phone scans it (`tauri-plugin-barcode-scanner`, windowed camera) and calls `pair_with_qr`; the client still sends only `HMAC(code, fingerprint)`, and refuses if the host's certificate is not exactly the fingerprint in the QR code. The code expires and works once, as before.
- **Projects.** `src-tauri/gen/android` is committed (Gradle project from `tauri android init`, with the multicast lock and manifest additions). `src-tauri/gen/apple` is created in CI by `tauri ios init --ci` because it needs macOS.
- **CI.** `.github/workflows/mobile.yml`: the simulated client-only check (clippy and tests), an Android debug APK (uploaded as an artifact) and an iOS simulator build, without signing. Store signing and publishing are part 2.

## Server mode and the `onyx` command (P40, P41)

- **Server mode.** `onyx-studio --server` starts the same host as the app but builds no window and no tray (`src-tauri/src/server_mode.rs`, `lib.rs`): sharing is on (HTTPS 47600, pinned certificate, pairing exactly as before), the AI manager, downloads and the daily update checks run, and the program ends cleanly on Ctrl+C or a stop request. `--pair` also prints the 6-digit code, how long it works, the grouped fingerprint and a QR code drawn with text, once, to the terminal (`onyx_core::servermode::render_pairing`); the code is never written to the log. The log is `<app data>/logs/server.log` (2 MB, then one older copy). On Windows a release build borrows the console it was started from.
- **Needs a display on Linux.** The window toolkit still starts (it needs a desktop session or a virtual display such as Xvfb) even though no window is made. A fully display-less host is a later step (see the packet's spec questions).
- **Start at sign-in without a window** (Settings > Advanced, per user, no admin rights): Windows adds `OnyxStudioServer` to `HKCU\...\Run` with `--server`; Linux writes `~/.config/systemd/user/onyx-studio.service` and runs `systemctl --user enable`. Turning it off removes both. `onyx_core::oshooks` builds the text and is unit-tested.
- **The `onyx` command** (`crates/cli`, binary `onyx`). Commands: `status`, `start`, `stop`, `models list|download|delete|use`, `chat "question"` (streams), `bench --name`, `devices list|remove|manage`, `update check|apply`, `pair`; `--json` on all prints `{"ok":true,"result":…}` or `{"ok":false,"error":{code,message,fix}}`. It finds the running app through the control channel; with no app running only `status`, `models list` and `devices …` work (they read the data folder), the rest say plainly that Onyx Studio must run. No new libraries: parsing is hand-written; HTTP is `reqwest` already in the app.
- **Bundling.** `scripts/build-cli.mjs <triple>` builds `onyx` and places it at `src-tauri/binaries/onyx-<triple>`; `src-tauri/tauri.cli.conf.json` adds it to `externalBin` for installer builds (kept out of the default config so tests and clippy don't need it). The installer puts `onyx` next to the app. Settings > Advanced > "Add the onyx command" puts it on the person's own PATH (Windows: the user `Path` value, same type kept; Linux and Mac: a link at `~/.local/bin/onyx`); it is off until ticked. Not available from an AppImage.
