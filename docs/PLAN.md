# Onyx Studio: MVP plan

_Status: MVP built (early access), updated 2026-12-17. This plan is the spec it was built from._

## What we’re building

Onyx Studio is a free desktop app that installs Basalt for your NVIDIA RTX 50-series GPU in one click, then lets you browse, download and chat with Basalt models the way LM Studio does. The name is a companion to Basalt: another dark stone.

**Who it’s for:** anyone with an RTX 50-series (Blackwell) card, including people who have never run AI on their own PC and don’t know what a GPU driver or a context window is. Power users get every Basalt setting too, one click away.

**Principles**

- **One click to a working chat.** A new user goes from installer to first reply without opening a terminal, editing a file or knowing any AI terms.
- **Ask in everyday words.** Setup asks what the person wants to do (chat, read pictures, read documents), not which model or settings they want, and recommends an answer with the reason.
- **Automatic by default, adjustable when asked.** Onyx Studio sets every Basalt parameter for this PC and these goals. An Advanced view shows what power users change, each with a plain explanation and a reset.
- **Honest about hardware.** Every model shows whether it fits this PC, runs with RAM help, or won’t run, using Basalt’s own memory planner.
- **Never a dead end.** Every problem says what happened, why, and offers one button to fix it. Setup and downloads can be closed and resumed at any point.
- **Local first, cloud when chosen.** Basalt models run on the PC and nothing leaves it. Cloud models (ChatGPT, Claude and others) are opt-in with the user’s own key, clearly labelled, and can be swapped with local models mid-conversation.
- **Never break Basalt.** The app manages Basalt from the outside: official release files, Basalt’s own config format and checks. No forks, no patches.
- **Small and light.** It must not compete with Basalt for RAM or VRAM. Target: installer under 20 MB, under 150 MB RAM while idle.

## MVP scope

The MVP covers five screens on Windows x64 and Linux x64: Setup, Models, Chat, Dashboard and Settings. Everything else waits until those feel solid.

| Area | MVP | Later |
| --- | --- | --- |
| Guided install | Detect GPU, driver, RAM and disk; download and verify Basalt; set up Python and cuBLAS; run Basalt’s health check | Driver update helper, repair button, uninstall |
| Models | Curated catalog of published Basalt packs, fit badge per model, resumable download, delete | Hugging Face search for new community packs, converting GGUF or safetensors models |
| Running | One active model, start/stop, loading progress, auto-chosen settings | Several models with hot-swap, multi-GPU modes (peer, split, pool) |
| Chat | Streaming chat, conversation history, image attach, reasoning on/off | Video input, tools, documents, presets |
| Dashboard | Tokens/sec, VRAM and RAM bars, experts on GPU vs RAM vs SSD | History graphs, benchmark button |
| Platforms | Hosts: Windows x64, Linux x64. Clients: Windows, macOS, Linux | Phone apps (iOS, Android); Windows/Linux Arm64 hosts (RTX Spark, DGX Spark) |
| Updates | Shows when a new Basalt release exists | One-click Basalt and app auto-update |

**Also in the MVP: cloud models.** Optional connections to OpenAI (ChatGPT models), Anthropic (Claude), Google (Gemini), OpenRouter and any OpenAI-compatible server (including LM Studio or another Basalt PC), shown in the same model picker as local models. Usage tracking and team keys come later.

Basalt runs only on NVIDIA RTX 50-series cards under Windows and Linux, so only those PCs can run models. A Mac, a phone or a PC without such a card will run Onyx Studio as a remote: it connects to a Basalt PC on the same network and offers the same chat, models and settings. The MVP includes this client mode on Windows, macOS and Linux; phone apps come later.

## Guided setup for beginners

The first run is a short wizard that assumes no AI or technical knowledge: each screen asks one question in everyday words, recommends an answer and says why.

### Host or client: decided on first launch

The installer is the same small download (about 10 MB) on every computer. On first launch, Onyx Studio checks the hardware before installing anything else, and the result decides the computer’s role:

| Check | Needed to host | Recommended | If it fails |
| --- | --- | --- | --- |
| Graphics card | NVIDIA RTX 50-series (compute capability 12.0, or 12.1 on Arm) | RTX 5070 Ti or better | Client |
| Graphics memory | 8 GB (small models only) | 16 GB or more | Client below 8 GB; limited model list from 8 to 15 GB |
| NVIDIA driver | 580 or newer | Latest | Fix with a link and **Check again**, or continue as client |
| Operating system | Windows 10 1903+ or 11 (x64); Linux x64 with glibc 2.38+ | Windows 11 or Ubuntu 24.04 | Client (macOS is always a client) |
| Processor | AVX2 support | 8 cores or more | Client |
| System memory | 16 GB | 32 GB or more | Client below 16 GB; warning from 16 to 31 GB |
| Free disk space | 40 GB on one drive | 100 GB on an SSD | Ask to free space or pick another drive |

The outcome is one of three plain messages:

- **“This PC can run AI models.”** Setup continues as a host.
- **“This PC can run smaller AI models.”** Setup continues as a host, says what limits it (for example 8 GB of graphics memory), and only recommends models that fit.
- **“This computer can’t run Basalt models, but it can use them.”** It installs as a client and offers two choices: **Connect to a host PC on my network** (Onyx Studio finds hosts automatically, or the user types an address, then enters the 6-digit code shown on the host) or **Use a cloud AI** with their own key.

The role is never final: **Settings > This computer** shows the check results, can re-run them after a hardware upgrade, and can switch between host and client. A host can also use another host or cloud models, so one person with two PCs can use either.

1. **Welcome.** What Onyx Studio does in two sentences, how long setup takes (about 10 minutes plus the download), and how much it will download.
2. **Check this PC.** Runs the host checks above on its own and reports in plain words: “Your graphics card can run Basalt”, “You have room for 3 models on drive E:”. Technical results sit behind **Show details**.
3. **Where to keep your models.** A list of drives with free space and speed (“Fast SSD, recommended”, “Hard drive, slower”). Onyx Studio suggests the fastest drive with enough room and creates an `Onyx Studio Models` folder there. It explains that each model is one large file of 25 to 35 GB, about the size of a big video game.
4. **What do you want to do?** Tick one or more goals: *Chat and write*, *Help with code*, *Understand pictures and screenshots*, *Understand videos*, *Read long documents and PDFs*. Nothing here mentions models or settings.
5. **Your recommended model.** One card: the model that does every ticked goal and fits this PC best, with icons for what it can do, its fit badge, size and estimated download time. **Download and set up** is the main button; **See other models** is a quiet link.
6. **Setting up.** One progress screen for Basalt, its tools and the model, with time left. The person can close the app and it continues next time.
7. **Say hello.** Chat opens with three suggested first messages matched to the goals, such as “Drag in a photo and ask what’s in it”.

**Help everywhere**

- Terms are explained on hover the first time they appear: *model*, *graphics card memory*, *conversation length* (how much of the chat the AI can remember).
- Errors say what happened, why and what to do, with one fix button, e.g. “Your NVIDIA driver is too old. **Open NVIDIA’s download page**, install it, then **Check again**.” The raw log sits behind **Show details** with a **Copy for support** button.
- **Use recommended settings** is always one click away, on every settings screen.
- A **Help** link on each screen opens the matching page on docs.tuvima.com.

**Where models are stored**

- One library folder holds all models; each model gets its own subfolder (`<Library>\Qwen4-35B-A3B\`) with its files and a small `onyx.json` recording where it came from, its version, checksum and download date.
- The Models screen shows the size and drive of each model, with **Move**, **Open folder** and **Delete** buttons.
- When a drive is too full, Onyx Studio says so before downloading, shows how much space is missing, and offers another drive or deleting an unused model.
- A model on a hard drive still works: Onyx Studio switches Basalt to read its lookup table from memory instead of disk (`ple-io ram`) when there’s enough RAM, otherwise it warns that replies will start more slowly.
- A library on an external drive that isn’t plugged in gets a friendly “Connect drive F: or choose another folder” message, not an error.

**From goals to Basalt settings**

| Goal shown to the user | What the model must support | What Onyx Studio turns on |
| --- | --- | --- |
| Chat and write | Text | Nothing extra |
| Help with code | Text and tool calls | A coding-friendly system prompt preset; the “Connect other apps” card |
| Understand pictures and screenshots | Image input | `vision: dynamic`; image attach in chat |
| Understand videos | Video input (Qwen4-35B-A3B, Qwen3.8-27B, Qwen3.8-Flash-Next) | `vision: dynamic`; offers to download FFmpeg, which Basalt needs for video |
| Read long documents and PDFs | Long context | The longest conversation length that fits; PDF and text attach |

The recommendation ranks models that support every ticked goal by fit (on GPU first), then by speed on this card.

## First-run flow

```mermaid
flowchart TD
    A[Check graphics card, memory, OS and disk] --> B{RTX 50-series GPU?}
    B -- no --> B1[Set up as a client instead<br/>Connect to a host PC, or use cloud AI]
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

A computer without an RTX 50-series card isn’t a dead end: it becomes a client. Setup only pauses for problems the user can fix, a driver older than 580 or a Linux system older than glibc 2.38, and each pause explains the fix (or offers client mode instead).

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

## Settings: automatic, with an Advanced view

Every Basalt parameter is set automatically from this PC and the user’s goals; the Settings screen has a **Simple** view for everyone and an **Advanced** view for power users.

**Simple view** (three choices, each with a one-line explanation and its memory cost):

- **Conversation length:** Standard, Long or Longest. Sets how much of a chat or document the AI can remember (`max-context`: 32K, 128K, or the largest the memory planner allows).
- **Thinking:** Off, Quick or Deep. How hard the model thinks before answering (reasoning effort `none`, `low`, `high`); also changeable per chat.
- **Save memory:** a switch that stores the conversation more compactly (`kv: nvfp4`), useful on tighter PCs, at a very small quality cost.

**Advanced view**

| Setting (as labelled) | Basalt option | Recommended value | When a power user changes it |
| --- | --- | --- | --- |
| Conversation length (exact) | `max-context` | Largest that starts, up to 131,072 | Longer documents or chats; costs graphics memory |
| Conversation memory format | `kv` | `int8` | `nvfp4` to save memory; `fp16` for exact results |
| Speed-up helper (drafting) | `drafter`, `spec` | Basalt’s default for the model | Try `mtp` or `dflash2` for your kind of prompts; 0 turns it off |
| Pictures and video | `vision`, `video-max-tokens` | `dynamic` when the model reads images | Off to save memory; a GPU number to use a second card; a bigger video budget for long clips |
| Where model parts live | `mmap-experts`, `resident-budget-gib` | From free RAM at start | Lock more in RAM for speed, or less to leave RAM for other apps |
| Disk reads | `ple-io` | `direct` on an SSD, `ram` on a hard drive | `ram` for slightly faster replies when RAM is plentiful |
| Graphics cards | `gpu`, `gpu-mode`, `gpu-share` | One card; `peer` offered when two RTX 50-series cards are found | Use several cards, or a different main card |
| Chats at once | `max-running` | 1 | Serve several apps or people at the same time |
| Creativity | temperature, top-p, top-k | The model’s own defaults | More creative or more precise answers |
| Sharing on your network | `host`, `port`, API key | Only this PC (`127.0.0.1`), port 8080 | Let other devices use it; an API key is then required |
| Model folder | (Onyx Studio) | Chosen in setup | Move the library to another drive |

**Guard rails**

- Before saving, a change runs Basalt’s memory planner and shows **Fits**, **Runs with RAM help** or **Won’t start** with the reason, so a power user can’t save a setting that breaks the start.
- Changes that need a restart say so and offer **Restart now**.
- Each row has a **Reset** link; the screen has **Use recommended settings**.
- **Presets:** Recommended, Longest memory and Fastest replies, plus **Save as preset** for the user’s own.
- **Show the Basalt config** opens the exact `basalt_config.json` Onyx Studio wrote, read-only, so power users can see and copy it.

## Added after the screen mockups

These decisions came from reviewing the mockups on 2026-12-17 and are part of the MVP.

**Where things go (setup step 3)**

- Three locations, each with its own Change button: **Onyx Studio** (about 0.2 GB, default the user’s local app data folder, no admin rights), **Basalt engine** (about 3 GB with Python and cuBLAS, default beside the app, one folder per version) and **Models** (the big files).
- Each drive is listed with its type (NVMe SSD, SATA SSD, hard drive), free and total space. The default models drive is the fastest drive with the most free space.
- Plain warnings: a hard drive works but loads slowly and can slow replies (experts are read from disk with `mmap-experts`); the Windows drive fills up quickly; network drives are refused for models.

**Start with the OS and freeing memory**

- **Start with Windows** (login item on macOS and Linux), on by default for hosts: the app waits in the tray and loads no model until a request arrives (Basalt `lazy`).
- **When nobody is using it:** Always ready; Free memory when idle (recommended, 5, 15 or 60 minutes; Basalt `idle-unload` on Windows, `idle-sleep` on Linux, which wakes in about 4 s instead of a full load); or Only while the app is open. Conversations are kept either way.
- **Free the graphics card when a game starts:** unload while a full-screen app runs, reload after.
- **Hours for other devices:** days and times when paired devices may use the host; outside them the phone says the PC is off and offers a connected cloud model.
- **Keep this PC awake while sharing:** blocks OS sleep while devices are paired and within hours. Reaching the PC away from home (a private encrypted link) comes with the phone app.

**Projects**

- Projects group chats, with project instructions every chat starts with, files the model can read in every chat (kept on the PC) and a starting model. Moved from 1.x into the MVP.

**Model sources and links**

- Downloading lives inside the chat’s model picker too (tabs: On this PC, Get models, Cloud), as in Unsloth Studio and Bionic; the Models screen is a filterable list (on this PC, source, abilities, fit), sorted by best fit.
- Sources: **Onyx Studio picks** (an Onyx-maintained `catalog.json` in this repo, fetched at start so picks update without an app release), **Basalt’s official list** (`docs/models/models.json` in each release), **Hugging Face community** (search for `.basalt` files, labelled Community) and **Add from a link** (paste a Hugging Face URL).
- Optional **Hugging Face token** (read-only) in Settings, stored in the OS secure store: faster downloads, higher limits and gated models.
- GGUF links get a plain “made for other apps” message. **CivitAI** is not a source: it hosts image-generation models, which Basalt doesn’t run; revisit with image generation.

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
- **Theme:** dark by default, light optional. Stone greys from the logo with one orange “ember” accent (#ff7900, dark text on it) for the main action, current step, progress and running status; 14 px base text; Inter for all text, as on other Tuvima products (Tuvima Sans only in the logo); rounded 8 px corners; no clutter. Full tokens and rules: [BRAND.md](BRAND.md).
- **Language:** plain words. “Runs with RAM help”, not “verdict: ram”. Technical detail sits behind “Show details”.
- **Feedback everywhere:** nothing slow happens without a progress bar, a time estimate and a way to cancel.

Before building screens, mock the Setup wizard, Models grid and Chat as HTML in Claude, then lock them as the spec for packets P4, P6 and P10.

## Tech stack and repo layout

The app uses Tauri 2: a Rust core for downloads, installs and process control, and a React + TypeScript interface in the system web view.

| Layer | Choice | Job |
| --- | --- | --- |
| App shell | Tauri 2 | Window, tray, installers (MSI/NSIS on Windows, AppImage and .deb on Linux, .dmg on macOS; iOS and Android builds later from the same project) |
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

## Platforms and the path to mobile

Onyx Studio is split into a host service that does the work and screens that can run on any device, so a Mac app and phone apps later reuse the same code instead of starting over.

```mermaid
flowchart LR
    subgraph HOST["Host PC (RTX 50-series, Windows or Linux)"]
        S["Onyx host service<br/>installs Basalt, downloads models,<br/>chooses settings, answers the Onyx API"]
        B["Basalt<br/>runs the models"]
        M["Models folder"]
        S -- starts and configures --> B
        B -- reads --> M
    end
    L["Onyx app on this PC<br/>(MVP)"] -- Tauri calls --> S
    MAC["Mac, or a PC that can't host<br/>(MVP: client app)"] -. Onyx API over home network, paired .-> S
    PH["Phone app<br/>(later)"] -. Onyx API over home network, paired .-> S
```

Only the host PC runs models; the Mac and phone apps are screens that reach the same host service after pairing.

| Piece | Runs on | Job |
| --- | --- | --- |
| Onyx host service (the Rust core) | A Windows or Linux PC with an RTX 50-series card | Installs and runs Basalt, downloads models, writes settings, and answers the Onyx API |
| Onyx screens (React) | Windows, macOS and Linux through Tauri; iPhone, iPad and Android later through Tauri’s mobile builds | Setup, Models, Chat, Dashboard, Settings |
| Basalt | The host PC only | Runs the models |

**Where each platform fits**

| Platform | Role | When |
| --- | --- | --- |
| Windows 10/11 x64 with an RTX 50-series card | Host and app | MVP |
| Linux x64 with an RTX 50-series card | Host and app | MVP |
| macOS (Apple silicon and Intel) | Client of a host PC, or cloud models | MVP |
| Windows or Linux without an RTX 50-series card | Remote app | MVP |
| iPhone, iPad, Android | Remote app | Later |
| Windows or Linux Arm64 with Blackwell (RTX Spark, DGX Spark) | Host and app | Later |

**Rules that keep the door open**

- **The screens never touch files or programs directly.** Everything goes through the Onyx API: on the same PC as Tauri commands, from another device as the same calls over the network. A Mac or phone version then becomes a screens-only job.
- **Responsive from day one.** The left rail becomes bottom tabs below 700 px wide; buttons and rows are at least 44 px tall for touch.
- **Desktop-only features sit behind one interface** (folder pickers, tray icon, auto-start), with a remote version or a hidden button elsewhere.
- **Remote access is off by default.** Turning on **Use from other devices** shows a 6-digit pairing code. Each device gets its own key and can be removed. Traffic stays on the home network and is encrypted; there is no cloud relay.
- **A computer that can’t run Basalt says so kindly**: “This computer can’t run Basalt models, but it can use a PC that does”, then **Find a Basalt PC on my network** or **Enter its address**.

## Cloud models alongside local ones

Users can add ChatGPT, Claude, Gemini and other cloud models with their own API keys; they sit in the same model picker as Basalt models, and one conversation can move between them at any point.

| Provider | What the user enters | What it adds |
| --- | --- | --- |
| OpenAI | API key | ChatGPT’s GPT models, with images |
| Anthropic | API key | Claude models, with images and documents |
| Google | Gemini API key | Gemini models |
| OpenRouter | API key | Many companies’ models through one key |
| Any OpenAI-compatible server | Address, and a key if it needs one | LM Studio, another Basalt PC, a company’s own server |

A ChatGPT Plus or Claude Pro subscription usually doesn’t include API access: the connection screen explains in one line that an API key comes from the provider’s developer site and is billed per use, with a link to each provider’s key page.

**Switching models mid-conversation**

- The model picker has two groups, **On this PC** (free, private) and **Cloud** (paid per use, sends your messages to that company), each model with icons for what it can read.
- Conversations are stored in one neutral format (messages, pictures, documents, tool calls). Switching sends the conversation so far to the new model in its own API’s format.
- If the new model can’t read something in the conversation, such as a picture for a text-only model, Onyx Studio says so and offers to leave it out.
- One model’s hidden thinking is never passed to another.
- If the conversation is longer than the new model can hold, Onyx Studio offers to summarise the older part first.
- Each reply shows which model wrote it.

**Privacy and cost**

- Cloud is off until a key is added. The first message sent to a cloud model shows a one-time notice: “This message and the conversation so far will be sent to OpenAI.”
- Keys live in the operating system’s secure store (Windows Credential Manager, macOS Keychain, Linux Secret Service), never in config files or logs.
- Each cloud reply shows an estimated cost from its token counts; Settings shows a monthly estimate and an optional spending warning.
- Calls go straight from the device to the provider. There is no Onyx server in between.

**Where it shows up for beginners**

- After the first model is ready, setup offers an optional **Also connect a cloud AI?** step, skipped by default.
- On a Mac or PC that can’t run Basalt, cloud models are offered next to **Use a Basalt PC on my network**, so the app is useful on day one.
- Later, Onyx Studio’s own API can offer local and cloud models under one address, so other apps on the PC switch between them the same way.

## Full-featured roadmap

Beyond the MVP, Onyx Studio aims to cover what people use LM Studio and Unsloth Studio for, for Basalt models, and to beat them where Basalt’s speed and memory planner give it an edge. Releases: **MVP** (first release), **1.x** (the months after), **2.x** (remote and mobile), **Later** (needs research or Basalt changes).

### Models

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Search, download and fit check | LM Studio, Unsloth | Catalog plus Basalt’s memory planner | MVP |
| Search Hugging Face for new community `.basalt` packs | LM Studio | Search the Hub for `.basalt` files; badge unknown uploaders | 1.x |
| Update alerts for Basalt and models | LM Studio | Signed release manifest; model file hash changes | 1.x |
| Convert a model to Basalt’s format | Unsloth (export) | Run Basalt’s own converter on a supported checkpoint or GGUF, with progress and a fit check | Later |
| Model card: what it’s good at, licence, languages | LM Studio | From Hugging Face and the catalog overrides | 1.x |
| Storage clean-up | LM Studio | Show unused models and old Basalt versions; one-click remove | 1.x |

### Chat

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Pictures, documents and PDFs in chat | LM Studio, Unsloth | Basalt reads images, PDFs and text natively | MVP |
| Video in chat | (neither, as shown) | Basalt’s video input plus FFmpeg | MVP |
| Edit a message, regenerate, branch a conversation | LM Studio | Neutral conversation format keeps every branch | 1.x |
| Find in a chat and search all chats | LM Studio | Local search index | 1.x |
| Export a chat to Markdown or PDF | LM Studio | Built in | 1.x |
| Presets: saved system prompts and settings | LM Studio | Per-chat preset picker, shareable as a file | 1.x |
| Structured output (JSON that follows a schema) | LM Studio | Basalt’s JSON mode, exposed in Advanced | 1.x |
| Compare models side by side | Unsloth (Model Arena) | Same prompt to two models, local or cloud | 1.x |
| Talk and listen (voice in, read aloud) | (neither, as shown) | Speech models running beside Basalt | Later |

Unsloth Studio also runs image and video generation models. Basalt doesn’t generate pictures, so Onyx Studio would offer this only through a cloud model (Later).

### Projects and documents

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Projects: a folder of files plus its chats | LM Studio | Files attached to a project, reused across its chats | 1.x |
| Chat with long documents | LM Studio (built-in RAG) | Basalt’s long context (up to 1M tokens on some models) holds whole documents instead of searching snippets; search-based lookup added only when a project outgrows memory | 1.x |
| Turn documents into training data | Unsloth (Data Recipes) | Hand off to Unsloth Studio | Later |

### Tools and agents

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Tool calling | LM Studio, Unsloth | Basalt’s tool calls; Onyx Studio runs the tools | 1.x |
| MCP tools (connect apps and services) | LM Studio | Built-in MCP host with an approval prompt per tool | 1.x |
| Web search with cited sources | Unsloth | Optional search provider; results cited in the reply | 1.x |
| Run code safely | Unsloth | Sandboxed Python and shell with a per-run approval | 2.x |
| Agent that works with files and folders | LM Studio (Bionic) | Agent mode limited to folders the user picks, every change shown first | Later |
| One-click setup for Claude Code, Codex, Cursor, OpenCode | Unsloth (Start command), LM Studio | “Connect an app” writes the right settings for each tool | 1.x |

### Speed and hardware

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Speculative decoding (speed-up helper) | LM Studio | Basalt’s MTP and DFlash 2 drafters, on by default | MVP |
| KV cache formats | LM Studio | `int8`, `nvfp4` and others in Advanced | MVP |
| Multi-GPU | LM Studio, Unsloth | Basalt’s peer, split and pool modes, previewed by the memory planner | 1.x |
| Serve several requests at once | LM Studio | Basalt’s continuous batching (`max-running`) | 1.x |
| Test my speed | (neither, as shown) | Runs `basalt-bench` and shows tokens/sec per task | 1.x |
| Auto-tune this PC | (neither, as shown) | Saves Basalt’s learned expert placement and tries drafter and CPU-thread settings, keeping the fastest | 1.x |
| Free the graphics card for games | (neither, as shown) | Basalt’s sleep: release VRAM when idle or when a game starts, reload on the next message | 1.x |

### Connect and share

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| OpenAI and Anthropic compatible server | LM Studio, Unsloth | Basalt’s built-in APIs; Onyx Studio shows the address and keys | MVP |
| Cloud providers in the same picker | Unsloth, LM Studio (Bionic) | Own keys, mid-chat switching | MVP |
| Use the PC from another device | LM Studio (LM Link), Unsloth (tunnel) | Client mode, paired on the home network | MVP (desktop), 2.x (phone) |
| Phone app | LM Studio (Locally, iPhone and iPad) | Same screens through Tauri mobile, using the paired PC or cloud | 2.x |
| Run without a window on a server | LM Studio (llmster) | The host service on its own, managed from another device | 2.x |
| Command-line tool | LM Studio (`lms`) | `onyx` CLI over the same Onyx API | 2.x |

### Training and customising

| Feature | Seen in | How Onyx Studio does it | Release |
| --- | --- | --- | --- |
| Fine-tune a model on your own data | Unsloth | Hand off to Unsloth Studio, then convert the result to Basalt’s format if Basalt supports the architecture | Later |
| Steer a model’s style without training | (neither, as shown) | Basalt can load control vectors; exposed as “style” presets if they prove useful | Later |

**Where Onyx Studio can do better than both**

- **Speed on RTX 50-series cards:** Basalt is built only for them, so Onyx Studio can promise more speed per card than general-purpose apps.
- **Honest fit before download:** the memory planner says exactly where a model will sit across graphics card, RAM and SSD, not just “may not fit”.
- **Longest memory for documents:** whole books or codebases in one conversation on models that support up to 1M tokens.
- **Gamer friendly:** releases the graphics card on demand, so the same PC can game and run AI.
- **One place for local and cloud:** switch mid-conversation without a separate account or billing service in between.

Sources: [LM Studio blog](https://lmstudio.ai/blog), [LM Studio changelog](https://lmstudio.ai/changelog), [Unsloth Studio docs](https://unsloth.ai/docs/new/studio), as read on 2026-12-17.

## Work packets for Claude Code

The build splits into 16 small packets, all part of the MVP, each with its own files, scope limit and done check. Claude (Opus) locks the spec, writes each packet brief and reviews every finished diff against it. Luna takes mechanical packets and Sol takes multi-part ones, both at medium effort.

| # | Packet | Main files | Worker | Done when |
| --- | --- | --- | --- | --- |
| P0 | Scaffold Tauri 2 + React + Tailwind + shadcn as two parts: a `core` Rust library behind one Onyx API, and responsive screens that call only that API. CI builds on Windows, Ubuntu and macOS | repo root, `src-tauri/`, `crates/core/`, `.github/` | Luna | Empty app opens on Windows, Linux and macOS; the screens import nothing but the API client; CI green |
| P1 | Hardware checks: GPU, compute capability, VRAM, driver, OS version, CPU AVX2, RAM, disk, drive type (SSD or hard drive), glibc; returns host, limited host or client | `hardware.rs`, `commands.rs` | Sol | Returns correct JSON on the RTX 5080 PC; refuses a non-Blackwell card cleanly |
| P2 | Release fetch, minisign + SHA-256 verify, unpack per version | `release.rs` | Sol | Installs v0.8.0; a tampered file is refused (unit test) |
| P3 | Runtime: bundled uv, `uv sync`, cuBLAS wheel, DLL copy / `LD_LIBRARY_PATH` | `runtime.rs`, `tauri.conf.json` | Sol | `basalt doctor` reports cuBLAS 13 and Python OK |
| P4 | Beginner setup wizard: welcome, PC check in plain words, model folder picker with drive speed and space, goals, recommended model, one progress screen, first chat | `src/app/setup/`, `doctor.rs`, `library.rs` | Sol | A tester who has never run AI locally reaches a first reply unaided; every step resumable; no technical term without its hover explanation |
| P5 | Catalog: `models.json` + Hugging Face file listing + overrides, with each model’s abilities (text, images, video, long documents) | `catalog.rs`, `catalog-overrides.json` | Luna | Lists all packs with sizes and abilities; multi-part packs grouped |
| P6 | Resumable downloader + Models screen (size, drive, Move, Open folder, Delete) | `download.rs`, `src/app/models/` | Sol | Kill the app at 50%, reopen, resume; hash verified before “Ready”; moving a model keeps it working |
| P7 | Fit badge via `--gpu-plan`, and goal-based recommendation | `plan.rs`, `recommend.rs` | Sol | Qwen4 on the 5080 shows “Runs with RAM help”; ticking “Understand videos” only recommends video-capable models |
| P8 | Server manager and automatic settings engine: config writer from PC + goals, start/stop, health, logs | `server.rs`, `autoconfig.rs` | Sol | Starts Qwen4 with the same settings as today’s hand-made launcher, chosen automatically; clean stop; crash shows a plain message and the log |
| P9 | Dashboard from `/metrics` | `src/app/dashboard/` | Luna | Live tokens/sec, VRAM, RAM and expert placement match `nvidia-smi` |
| P10 | Chat: streaming, history, images, documents, thinking picker, suggested first messages | `src/app/chat/`, `lib/api/` | Sol | 1,000-token reply streams smoothly at \~200 tok/s; history survives restart in a provider-neutral format; usable at 390 px wide |
| P11 | Installers, app icon, first public build (MSI, AppImage, and a client-only .dmg for Macs) | `tauri.conf.json`, `.github/` | Luna | MSI and AppImage attached to a GitHub release |
| P12 | Settings: Simple and Advanced views, memory-planner guard rails, presets, read-only config view | `src/app/settings/`, `autoconfig.rs` | Sol | Every Advanced row maps to a Basalt option, shows Fits/Won’t start before saving, and resets; presets round-trip |
| P13 | Video support: offer and verify an FFmpeg download when a user picks video | `media.rs` | Luna | Ticking “Understand videos” installs FFmpeg next to Basalt and Basalt’s start line reports video on |
| P15 | Cloud models: OpenAI, Anthropic, Gemini, OpenRouter and OpenAI-compatible connections; keys in the OS secure store; mid-chat switching; cost estimates | `crates/core/providers/`, `src/app/settings/cloud/` | Sol | A chat started on Qwen4 continues on Claude and back with full context; a picture in the history is handled when switching to a text-only model; keys never appear in files or logs |
| P14 | Host and client mode: host-or-client decision from the hardware checks, Onyx API over the home network, pairing codes, per-device keys, “Find a host PC”; client-only macOS build | `crates/core/remote.rs`, `src/app/connect/` | Sol | A Mac pairs with the RTX 5080 PC, chats and downloads a model to it; a removed device is refused |

Order: P0 → P1 → P2 → P3 gives the install engine. P5 → P6 → P7 → P8 makes models download and run with automatic settings. P4 then wraps it all in the beginner wizard. P9, P10 and P12 can go in parallel after P8, and P15 (cloud models) follows P10; P14 (host and client mode) follows P8 and P10; P13 and P11 close the MVP. Phone apps come after it and reuse the same screens.

Each packet brief names: the files it may touch, what it must not change, the done check, and the tests to add. Anything outside that scope goes back to Claude for a spec update, not into the packet.

## Risks and open questions

The biggest risk is Basalt changing its flags or JSON between releases; pin tested versions and check every new release before offering it.

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Basalt changes config keys, `--gpu-plan` or `/metrics` fields | Setup or fit badges break | Pin a tested Basalt version; read `schema` fields; test each new release before marking it “recommended” |
| Only RTX 50-series cards run Basalt | Many PCs can’t run local models | Detect early, explain kindly, offer cloud models or a Basalt PC on the network |
| Unsigned installer | Windows SmartScreen and macOS warnings scare users | Buy code-signing certificates before public release, or document the warning |
| 34 GB+ downloads fail midway | Users give up | Resume, hash check, clear progress (P6) |
| Low free RAM (the 5080 PC had 13 GiB) | Basalt refuses to start | Auto-enable `mmap-experts` from the plan (P8) |
| Hugging Face rate limits or gated repos | Catalog or downloads fail | Cache listings; optional HF token in Settings |
| Linux glibc older than 2.38 | Basalt won’t start | Detect in P1; explain the fix |
| Cloud API keys leaked | Someone else runs up the user’s bill | OS secure store only; never logged; keys shown masked; one-click remove |
| Unexpected cloud bills | Users lose trust | Cost estimate per reply, monthly estimate, optional spending warning; cloud clearly labelled “paid per use” |
| Cloud providers change their APIs | Cloud models stop working | One adapter per provider behind one interface; OpenAI-compatible fallback; tests against recorded responses |

**Open questions**

- [ ] Name: Onyx Studio. Before publishing, check it isn’t taken by another AI app; an open-source AI platform called Onyx existed as of 2025. Basalt is MIT-licensed, so bundling and redistributing it is allowed with the licence notice.
- [ ] Should the app offer the uncensored community packs if any appear in `.basalt` format, and with what warning?
- [ ] Decided: open source under the MIT License at github.com/Tuvima/onyx-studio; user docs on docs.tuvima.com.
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

Onyx Studio is an app for people who’ve never run AI on their own computer. You install it, and a short wizard asks plain questions: where to keep your models, and what you want to do (chat, read pictures, read documents, help with code). It then checks your PC, installs Basalt, picks a model that fits, downloads it, chooses all the technical settings for you, and opens a chat. If something goes wrong, it tells you what happened and gives you one button to fix it. Power users can open an Advanced view to change any Basalt setting, with a warning if a change won’t fit their PC. You can also connect ChatGPT, Claude or other cloud AI with your own key, and switch any conversation between your PC’s models and the cloud ones without starting over.

It’s built in two halves: a background service on the PC that does the work, and screens that talk to it. Onyx Studio checks your hardware first. A PC with an RTX 50-series card becomes a host that runs the models; any other PC or a Mac installs as a client that uses a host on your home network, or cloud AI. Phone apps can later do the same. The work is 16 small jobs for Claude Code to reach the first version.
