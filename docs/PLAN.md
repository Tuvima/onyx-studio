# Onyx Studio: MVP plan

_Status: plan, written 2026-12-17. Nothing is built yet._

## What we’re building

Onyx Studio is a free desktop app that installs Basalt for your NVIDIA RTX 50-series GPU in one click, then lets you browse, download and chat with Basalt models the way LM Studio does. The name is a companion to Basalt: another dark stone.

**Who it’s for:** people with an RTX 50-series (Blackwell) card who want Basalt’s speed but not its command-line setup.

**Principles**

- **One click to a working chat.** A new user goes from installer to first reply without opening a terminal or editing a file.
- **Honest about hardware.** Every model shows whether it fits this PC, runs with RAM help, or won’t run, using Basalt’s own memory planner.
- **Never break Basalt.** The app manages Basalt from the outside: official release files, Basalt’s own config format and checks. No forks, no patches.
- **Small and light.** It must not compete with Basalt for RAM or VRAM. Target: installer under 20 MB, under 150 MB RAM while idle.
- **Simple first.** Every setting has a smart default; advanced options sit behind an Advanced toggle.

## MVP scope

The MVP covers five screens on Windows x64 and Linux x64: Setup, Models, Chat, Dashboard and Settings. Everything else waits until those feel solid.

| Area | MVP | Later |
| --- | --- | --- |
| Guided install | Detect GPU, driver, RAM and disk; download and verify Basalt; set up Python and cuBLAS; run Basalt’s health check | Driver update helper, repair button, uninstall |
| Models | Curated catalog of published Basalt packs, fit badge per model, resumable download, delete | Hugging Face search for new community packs, converting GGUF or safetensors models |
| Running | One active model, start/stop, loading progress, auto-chosen settings | Several models with hot-swap, multi-GPU modes (peer, split, pool) |
| Chat | Streaming chat, conversation history, image attach, reasoning on/off | Video input, tools, documents, presets |
| Dashboard | Tokens/sec, VRAM and RAM bars, experts on GPU vs RAM vs SSD | History graphs, benchmark button |
| Platforms | Windows x64, Linux x64 | Windows/Linux Arm64 (RTX Spark, DGX Spark), headless browser mode for servers |
| Updates | Shows when a new Basalt release exists | One-click Basalt and app auto-update |

macOS is out of scope: Basalt itself only runs on NVIDIA Blackwell GPUs under Windows and Linux.

## First-run flow

```mermaid
flowchart TD
    A[Check GPU, driver, RAM and disk] --> B{RTX 50-series GPU?}
    B -- no --> B1[Stop: needs an RTX 50-series GPU<br/>Suggest LM Studio instead]
    B -- yes --> C{Driver 580 or newer?}
    C -- no --> C1[Link to the NVIDIA driver page<br/>User updates, then presses Re-check]
    C1 -- re-check --> C
    C -- yes --> D{Linux: glibc 2.38+?}
    D -- no --> D1[Explain the fix<br/>Upgrade the OS or use Basalt's container]
    D -- yes, or Windows --> E[Download Basalt, check signature + SHA-256]
    E --> F[Set up Python with uv, and cuBLAS 13]
    F --> G[Health check: basalt doctor --json]
    G --> H[Ready: suggest a model that fits]
```

The install only stops for three things it can’t fix itself: a non-RTX 50 card, a driver older than 580, or a Linux system older than glibc 2.38. Each stop explains the fix.

## How the guided install works

The installer repeats exactly what worked by hand on the RTX 5080 test PC on 2026-12-17, automated and verified. No admin rights and no full CUDA toolkit are needed.

1. **Check the GPU.** Run `nvidia-smi --query-gpu=index,name,memory.total,driver_version,compute_cap --format=csv`. Basalt needs compute capability 12.0 (x64) or 12.1 (Arm64). Any other card gets a clear “Basalt needs an RTX 50-series GPU” screen with a link to LM Studio as the alternative.
2. **Check the driver.** The major version must be at least `min_driver` from the release manifest (580 today). Too old: show the NVIDIA driver download page and a Re-check button.
3. **Check RAM and disk.** Total and free RAM; free space on the chosen library drive. Warn below 32 GB RAM or 60 GB free disk; Qwen4-35B-A3B alone is 34 GB.
4. **Pick the Basalt release.** Read the latest GitHub release of `jesdga95/basalt`, download `release.json` and `release.json.minisig`, and verify the signature against the public key Basalt pins in `docs/release-manifest.md`. Pin that key in the app too.
5. **Download and unpack.** Choose the asset for the platform (`windows-x64`, `linux-x64`, later the Arm64 builds), check its SHA-256 against the manifest, then unpack into the app’s data folder, e.g. `%LOCALAPPDATA%\OnyxStudio\basalt\v0.8.0`. Keep one folder per version so an update can roll back.
6. **Linux only: check glibc.** The Linux archive needs glibc 2.38+ and GCC 13’s libstdc++, so it won’t start on Ubuntu 22.04. Detect this and explain (upgrade the OS or use Basalt’s container image) instead of failing later.
7. **Python environment.** Bundle the `uv` binary with the app; don’t pipe an install script from the internet. Run `uv sync` in the Basalt folder; uv fetches Python 3.12 if needed and installs the packages `uv.lock` pins.
8. **cuBLAS 13.** Create a small side venv and `uv pip install "nvidia-cublas>=13,<14"`. On Windows copy `cublas64_13.dll` and `cublasLt64_13.dll` from `nvidia/cu13/bin/x86_64` next to `basalt.exe`. On Linux point `LD_LIBRARY_PATH` at the wheel’s lib folder when starting Basalt, unless `ldconfig` already finds cuBLAS 13.
9. **Health check.** Run `basalt doctor --json --models-dir <library>`. It returns driver, GPUs, cuBLAS, RAM, Python and disk, with one `ok`/`warn`/`fail` check each. Show it as a checklist with green ticks; any `fail` shows its own fix text.
10. **Recommend a first model.** Pick from the catalog by VRAM and RAM (Qwen4-35B-A3B NVFP4 for 16 GB cards) and offer “Download and start”.

Every step writes to a setup log the user can copy, and every step can be retried on its own.

## Model library

The Models screen lists every published Basalt pack with a fit badge for this PC, and downloads with one click, resuming after interruptions.

**Catalog source**

- Seed from `docs/models/models.json` inside the installed Basalt release: 12 models with id, name, max context, inputs (text, image, video), max GPUs and the Hugging Face repo of each pack.
- For each repo, list its files through the Hugging Face API and keep the `.basalt` files with their sizes. One repo can hold several packs, e.g. NVFP4 and MXFP8 for Qwen4.
- Ship an app-side `catalog-overrides.json` for friendly names, a one-line description, a “recommended for 16 GB” flag and known community packs (STQ, hybrids). Update it with app releases.
- Multi-part packs (`NAME-01.basalt`, `NAME-02.basalt`, …) download as one item, keep their exact names in one folder, and start from part 1.

**Fit badge**

Run `basalt --model <pack> --serve --kv int8 --max-context <ctx> --gpu 0 --gpu-plan`. It reads only the pack’s header and small sections, so the app can fetch only those byte ranges (a few MB) with Range requests and plan before the full download. Verify this works in packet P7. Map its `memory.verdict` to a badge:

| Verdict | Badge | Meaning for the user |
| --- | --- | --- |
| `fits` | Fits on GPU | Fastest; all experts stay on the card |
| `ram` | Runs with RAM help | Works; some experts in RAM or on the SSD |
| `no` | Won’t run | Show the planner’s `why` in plain words |

Before a download, estimate from the pack size and VRAM, labelled “estimate”. Models whose plan answers `memory: null` get the estimate only.

**Downloads**

- Use Hugging Face `resolve` URLs with HTTP Range requests: resume after a crash, pause and resume buttons, speed and time-left.
- Write to `<name>.basalt.part` and rename only after the size matches and the SHA-256 matches Hugging Face’s LFS hash.
- Check free disk before starting; one download at a time in the MVP.
- Library folder is user-chosen (default the app data drive; suggest the fastest NVMe drive, since `--ple-io direct` reads part of Qwen4’s table from disk).

## Running Basalt

The app writes Basalt’s own `basalt_config.json` (version 2) and starts `basalt serve --config` as a child process, so a user can always run the same setup without the app.

**Smart defaults** (from Basalt’s docs and the RTX 5080 test):

| Setting | Default | Why |
| --- | --- | --- |
| `kv` | `int8` | Basalt’s recommendation: half of fp16’s VRAM at no measured quality cost |
| `max-context` | Largest power of two up to 131,072 that the plan says starts | Long chats without refusing to start |
| `drafter` | Basalt’s default (`dmtp` where the pack has both drafters) | Fastest speculative drafting; user can pick `mtp`, `dflash2` or off |
| `vision` | `dynamic` | Images on the GPU, no VRAM held between images |
| `ple-io` | `direct` | Reads Qwen4’s n-gram table from the SSD, saving about 11 GB of RAM |
| `mmap-experts` | On when the plan’s host experts don’t fit free RAM | The test PC refused to start without it (16 GiB needed, 13 GiB free) |
| `checkpoint-pool-mib` | 1024 | Less pinned RAM; fine for one user |
| `host` / `port` | `127.0.0.1` / first free port from 8080 | Local only by default |

**Lifecycle**

- Start: run `doctor --json` with the config, then start the server. Show a loading screen fed by `/health` (`loading`, `percent`, `loaded`).
- Stop: graceful shutdown first, kill after a timeout. Also stop Basalt when the app quits, unless “keep server running” is on.
- Switch model: MVP rewrites the config and restarts. Later: list several models and use `POST /v1/load`.
- Crash: capture Basalt’s console output to a log file and show its last lines with a Restart button.
- Port in use by another Basalt: offer to attach to it instead of starting a second one.

## Chat and dashboard

Chat talks to Basalt’s OpenAI-compatible API, and the dashboard reads Basalt’s `/metrics`. Both stay smooth at about 200 tokens per second.

**Chat**

- Stream from `POST /v1/chat/completions` with `stream: true`. Render in batches every 50 ms (about 20 updates a second), never once per token.
- Markdown with code highlighting; thinking shown in a collapsible “Reasoning” block; Stop button.
- Reasoning effort picker from `/v1/models` (`max`, `high`, `low`, `none`).
- Image attach when the model lists `image` in its inputs.
- Conversations saved locally as JSON (SQLite later); rename, delete, search by title.
- Per-chat system prompt and temperature under an Advanced panel; defaults come from the model.
- Under each reply: tokens, tokens/sec, time to first token.

**Dashboard**

Poll `/metrics` (JSON) every 1–2 s while visible and show:

- Live tokens/sec and draft acceptance rate.
- VRAM bar split into weights, KV cache, experts and free.
- Experts: on GPU (`expert_slots`) vs RAM/SSD (`spill.experts`) out of `expert_total`.
- System RAM used vs total, with a warning near Basalt’s RAM guard.
- Context used vs capacity for the active chat.

Also show a copyable “Connect other apps” card with the base URL `http://127.0.0.1:<port>/v1`, model alias and example curl, so tools like Claude Code, Cursor or the user’s own apps can point at Basalt.

## Look and feel

The app follows LM Studio’s and Unsloth Studio’s layout: a dark, calm workspace with a left icon rail and one job per screen.

- **Left rail:** Chat, Models, Dashboard, Settings, with a status dot at the bottom (grey stopped, amber loading, green running).
- **Top bar in Chat:** model picker showing the loaded model, its fit badge and a Load/Eject button, as in LM Studio.
- **Models screen:** cards in a grid with name, size, inputs (text/image/video icons), fit badge and one primary button: Download, Downloading 43%, Load or Loaded.
- **Setup wizard:** full-window steps with a progress line; each check is a row that turns from spinner to green tick or red cross with its fix.
- **Theme:** dark by default, light optional. Stone greys from the logo with one orange "ember" accent (`#ff7900`, dark text on it) for the main action, current step, progress and running status; 14 px base text; Tuvima Sans for titles; rounded 8 px corners; no clutter. Full tokens and rules: [BRAND.md](BRAND.md).
- **Language:** plain words. “Runs with RAM help”, not “verdict: ram”. Technical detail sits behind “Show details”.
- **Feedback everywhere:** nothing slow happens without a progress bar, a time estimate and a way to cancel.

Before building screens, mock the Setup wizard, Models grid and Chat as HTML in Claude, then lock them as the spec for packets P4, P6 and P10.

## Tech stack and repo layout

The app uses Tauri 2: a Rust core for downloads, installs and process control, and a React + TypeScript interface in the system web view.

| Layer | Choice | Job |
| --- | --- | --- |
| App shell | Tauri 2 | Window, tray, installers (MSI/NSIS on Windows, AppImage and .deb on Linux) |
| Core | Rust: `tokio`, `reqwest` (rustls, streaming), `serde`, `sha2`, `minisign-verify`, `zip`, `tar` + `flate2`, `sysinfo`, `directories` | GPU and RAM checks, release download and verify, unpacking, uv and cuBLAS setup, model downloads, starting and watching Basalt |
| Bundled tool | `uv` binary as a Tauri sidecar | Python environment without asking the user to install anything |
| Interface | React 19, TypeScript, Vite, Tailwind CSS, shadcn/ui, Zustand, TanStack Query, react-markdown | Screens, state, chat rendering |
| Chat transport | The UI calls Basalt’s API directly on `127.0.0.1`; the core proxies only if the web view blocks it | Lowest latency for streaming |
| CI | GitHub Actions on Windows and Ubuntu runners | Lint, test, build installers on tags |

```
onyx-studio/
  CLAUDE.md
  docs/
    PLAN.md              this document
    SPEC-screens/        locked HTML mockups
  src-tauri/
    src/
      main.rs
      commands.rs        functions the UI calls
      hardware.rs        nvidia-smi, RAM, disk, glibc
      release.rs         GitHub release, minisign, sha256, unpack
      runtime.rs         uv sync, cuBLAS setup
      doctor.rs          basalt doctor --json
      catalog.rs         models.json + Hugging Face listing
      download.rs        resumable downloads
      plan.rs            basalt --gpu-plan
      server.rs          config, start/stop, health, logs
    tauri.conf.json
  src/
    app/                 routes: setup, models, chat, dashboard, settings
    components/
    lib/api/             Tauri commands + Basalt HTTP client
    stores/
  catalog-overrides.json
```

App data lives in `%LOCALAPPDATA%\OnyxStudio` on Windows and `~/.local/share/onyx-studio` on Linux: `basalt/<version>/`, `models/` (or the chosen library), `config/`, `logs/`, `chats/`.

## Work packets for Claude Code

The build splits into 12 small packets, each with its own files, scope limit and done check. Claude (Opus) locks the spec, writes each packet brief and reviews every finished diff against it. Luna takes mechanical packets and Sol takes multi-part ones, both at medium effort.

| # | Packet | Main files | Worker | Done when |
| --- | --- | --- | --- | --- |
| P0 | Scaffold Tauri 2 + React + Tailwind + shadcn, CI that builds on Windows and Ubuntu | repo root, `src-tauri/`, `.github/` | Luna | Empty app opens on both OSes; CI green |
| P1 | Hardware checks: GPU, compute capability, driver, RAM, disk, glibc | `hardware.rs`, `commands.rs` | Sol | Returns correct JSON on the RTX 5080 PC; refuses a non-Blackwell card cleanly |
| P2 | Release fetch, minisign + SHA-256 verify, unpack per version | `release.rs` | Sol | Installs v0.8.0; a tampered file is refused (unit test) |
| P3 | Runtime: bundled uv, `uv sync`, cuBLAS wheel, DLL copy / `LD_LIBRARY_PATH` | `runtime.rs`, `tauri.conf.json` | Sol | `basalt doctor` reports cuBLAS 13 and Python OK |
| P4 | Setup wizard UI wired to P1–P3 and `doctor --json` | `src/app/setup/`, `doctor.rs` | Sol | Fresh PC to green checklist with no terminal; each step retryable |
| P5 | Catalog: `models.json` + Hugging Face file listing + overrides | `catalog.rs`, `catalog-overrides.json` | Luna | Lists all packs with sizes; multi-part packs grouped |
| P6 | Resumable downloader + Models screen | `download.rs`, `src/app/models/` | Sol | Kill the app at 50%, reopen, resume; hash verified before “Ready” |
| P7 | Fit badge via `--gpu-plan` | `plan.rs` | Sol | Qwen4 on the 5080 shows “Runs with RAM help”; header-only planning tested |
| P8 | Server manager: config writer, start/stop, health, logs, smart defaults | `server.rs`, `src/app/settings/` | Sol | Starts Qwen4 with the same settings as today’s launcher; clean stop; crash shows logs |
| P9 | Dashboard from `/metrics` | `src/app/dashboard/` | Luna | Live tokens/sec, VRAM, RAM and expert placement match `nvidia-smi` |
| P10 | Chat: streaming, history, images, reasoning picker | `src/app/chat/`, `lib/api/` | Sol | 1,000-token reply streams smoothly at \~200 tok/s; history survives restart |
| P11 | Installers, app icon, first public build | `tauri.conf.json`, `.github/` | Luna | Signed or clearly labelled MSI and AppImage attached to a GitHub release |

Order: P0 → P1 → P2 → P3 → P4 gives a working one-click install. P5 → P6 → P7 → P8 makes models run. P9 and P10 can go in parallel after P8, then P11.

Each packet brief names: the files it may touch, what it must not change, the done check, and the tests to add. Anything outside that scope goes back to Claude for a spec update, not into the packet.

## Risks and open questions

The biggest risk is Basalt changing its flags or JSON between releases; pin tested versions and check every new release before offering it.

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Basalt changes config keys, `--gpu-plan` or `/metrics` fields | Setup or fit badges break | Pin a tested Basalt version; read `schema` fields; test each new release before marking it “recommended” |
| Only RTX 50-series cards run Basalt | Most PCs can’t use the app | Detect early, explain kindly, link to LM Studio |
| Unsigned installer | Windows SmartScreen warnings scare users | Buy a code-signing certificate before public release, or document the warning |
| 34 GB+ downloads fail midway | Users give up | Resume, hash check, clear progress (P6) |
| Low free RAM (the 5080 PC had 13 GiB) | Basalt refuses to start | Auto-enable `mmap-experts` from the plan (P8) |
| Hugging Face rate limits or gated repos | Catalog or downloads fail | Cache listings; optional HF token in Settings |
| Linux glibc older than 2.38 | Basalt won’t start | Detect in P1; explain the fix |

**Open questions**

- [ ] Name: Onyx Studio. Before publishing, check it isn’t taken by another AI app; an open-source AI platform called Onyx existed as of 2025. Basalt is MIT-licensed, so bundling and redistributing it is allowed with the licence notice.
- [ ] Should the app offer the uncensored community packs if any appear in `.basalt` format, and with what warning?
- [x] Open source under the MIT License, at github.com/Tuvima/onyx-studio. User docs go in Tuvima Docs.
- [ ] Need a code-signing certificate for Windows before sharing beyond friends?

## Starter CLAUDE.md

Put this at the repo root and keep it under 200 lines; the full plan lives in `docs/PLAN.md`.

```markdown
# Onyx Studio

Desktop app (Tauri 2 + React/TS) that installs and runs the Basalt inference engine
for NVIDIA RTX 50-series GPUs: guided install, model library, chat, dashboard.
Full plan: docs/PLAN.md. Locked screen specs: docs/SPEC-screens/.

## Rules
- Manage Basalt from the outside only: official releases, its CLI, config v2, HTTP API.
  Never patch or fork Basalt.
- Verify every Basalt download: minisign signature on release.json, then SHA-256.
- Never require admin rights or the full CUDA toolkit. cuBLAS comes from the
  nvidia-cublas 13 wheel via the bundled uv.
- No network calls except GitHub releases, Hugging Face and the local Basalt server.
- Plain-language UI text; technical detail behind "Show details".
- Stream chat with batched renders (~50 ms), never one render per token.

## Work style
- Work one packet at a time (docs/PLAN.md, Work packets). Touch only its listed files.
- Out-of-scope needs: stop and write them under "Spec questions" in the PR description.
- Every packet adds tests for its done check. Run `pnpm lint`, `pnpm test`, `cargo test`.

## Commands
- Dev: `pnpm tauri dev`
- Build: `pnpm tauri build`
- Rust tests: `cd src-tauri && cargo test`

## Reference machine
Windows 11, RTX 5080 16 GB, 31 GB RAM, Basalt v0.8.0, Qwen4-35B-A3B NVFP4:
~200 tok/s with kv int8, 131072 ctx, mtp, vision dynamic, mmap-experts.
```

## Plain English summary

Onyx Studio is a small, LM Studio-style app for RTX 50-series PCs. You install it, click once, and it checks your graphics card, downloads and verifies Basalt, sets up everything Basalt needs, and suggests a model that fits your PC. You then pick models from a library that says plainly whether each one fits, download them with a progress bar that survives interruptions, and chat. A dashboard shows how fast it’s running and where the model sits in your GPU, RAM and SSD.

It’s built with Tauri (Rust behind the scenes, React for the screens), so it stays small and leaves your memory for the AI. The work is split into 12 small, checkable jobs for Claude Code: the first five give you the one-click install, the next four make models run, then chat, the dashboard and installers.
