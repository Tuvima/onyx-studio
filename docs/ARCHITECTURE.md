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
| P14 | `get_role`, `set_role`, `start_pairing`, `pair_with_host` (address, code, device name, optional announced fingerprint), `list_devices`, `remove_device`, `find_hosts`, `set_devices_cloud` |
