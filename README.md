<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/onyx-studio-wordmark-on-dark.svg">
    <img src="assets/brand/onyx-studio-wordmark-on-light.svg" alt="Onyx Studio" width="420">
  </picture>
</p>

# Onyx Studio

**Run powerful AI models on your own PC, without being a computer expert.** Onyx Studio is a free, open-source app that sets up the [Basalt](https://github.com/jesdga95/basalt) AI engine for you, helps you pick a model for what you want to do, downloads it to a folder you choose, sets every technical option automatically, and lets you chat with it, in the spirit of LM Studio and Unsloth Studio.

> **Status: early access.** All 16 work packets of the MVP are built. Expect rough edges, and please report what you find. The plan it was built from is in [docs/PLAN.md](docs/PLAN.md).

## Download

Installers for Windows (`.exe`), Linux (`.AppImage` and `.deb`) and macOS (`.dmg`, client only) are on the [Releases page](https://github.com/Tuvima/onyx-studio/releases). They are not code-signed yet:

- **Windows:** SmartScreen may say "Windows protected your PC". Choose **More info**, then **Run anyway**.
- **macOS:** right-click the app, choose **Open**, then **Open** again.

Each release's notes say which installers are signed. How signing works, and who may approve it: [CODE_SIGNING.md](CODE_SIGNING.md). Onyx Studio checks for updates itself (Settings › General); the Windows, AppImage and Mac installs update in place.

Onyx Studio installs for your user only and never asks for an admin password.

## At a glance

| | |
| --- | --- |
| **What** | A desktop app that installs the Basalt AI engine, downloads models and lets you chat with them, on your PC or from your other devices |
| **Who for** | Anyone with an NVIDIA RTX 50-series PC, no AI or command-line experience needed |
| **Runs on** | Windows and Linux (host and client), macOS (client) |
| **Privacy** | Models run on your own PC. No account, no telemetry. Cloud AI only if you add your own key |
| **Licence** | MIT, free and open source |

## How it works

```mermaid
flowchart LR
    A[Install Onyx Studio] --> B[Check this PC]
    B -->|RTX 50-series| C[Choose where things go<br/>app, engine, models]
    B -->|other computer| K[Set up as a client<br/>use a host PC or cloud AI]
    C --> D[Pick your goals]
    D --> E[Download Basalt + a model<br/>verified, resumable]
    E --> F[Chat]
```

1. **Check this PC.** Onyx Studio reads your graphics card, driver, memory and drives, and decides whether this computer can *host* models or should be a *client* of one that can.
2. **Where things go.** The app, the Basalt engine and your models each get a location. Models are big, so Onyx Studio suggests your fastest drive with the most room.
3. **Your goals.** Tick what you want to do (chat, code, pictures, video, long documents) and Onyx Studio recommends a model that does all of it and fits your PC.
4. **Install.** Basalt is downloaded from its official releases and checked (signature and SHA-256) before anything runs. Settings are chosen for your hardware.
5. **Chat.** Locally, or from another computer or your phone over your home network.

## Why

Basalt is one of the fastest ways to run large AI models such as Qwen4-35B-A3B on a single RTX 50-series card (about 200 tokens per second on an RTX 5080 in testing). Setting it up today means downloading releases, installing Python tools and math libraries, and writing config files by hand. Onyx Studio does all of that for you.

## What it will do

- **A guided setup in plain words.** A short wizard asks where to keep your models and what you want to do: chat and write, help with code, understand pictures, understand videos, or read long documents. It checks your PC, installs Basalt and everything it needs, and recommends a model that does what you asked and fits your PC. No terminal, no admin rights, no AI jargon.
- **Settings chosen for you.** Onyx Studio sets every Basalt option for your hardware and goals. A Simple view offers three everyday choices; an Advanced view gives power users every Basalt setting, with a warning before saving anything that won't fit.
- **Model library.** Every published Basalt model with an honest badge: *Fits on GPU*, *Runs with RAM help* or *Won't run*. Downloads resume if interrupted; you can see, move and delete models on any drive.
- **Chat and projects.** Streaming replies, saved conversations, pictures, videos and documents, and a choice of how hard the model thinks. Projects group chats with their own instructions and files.
- **Download from the chat.** The model picker has *On this PC*, *Get models* and *Cloud* tabs, so you never have to leave the conversation. Paste a Hugging Face link to add any Basalt model.
- **On demand.** Start with Windows, wait quietly in the tray, and free your graphics card when nobody is using it. Set the hours your phone and other devices may use it.
- **Dashboard.** Live speed, and where the model sits across your GPU, RAM and SSD.
- **Cloud models too, if you want them.** Connect ChatGPT, Claude, Gemini or any OpenAI-compatible service with your own API key. They sit next to your PC's models, and a conversation can switch between them without starting over. Cloud is off until you add a key.
- **Help when something goes wrong.** Every problem says what happened and offers one button to fix it.
- **Connect other apps.** Basalt speaks the OpenAI and Anthropic APIs, so tools such as Claude Code, Cursor or your own apps can use it.

## Requirements

These are needed for a computer to **host** (run the models). Onyx Studio checks them on first launch.

| | Needed |
| --- | --- |
| GPU | NVIDIA RTX 50-series (Blackwell), 8 GB or more (16 GB recommended). Other GPUs can't run Basalt. |
| Driver | NVIDIA driver 580 or newer |
| System | Windows 10 (1903) or 11, x64; or Linux x64 with glibc 2.38+ (for example Ubuntu 24.04). Arm64 later. |
| RAM | 16 GB minimum; 32 GB recommended for 35B-class models |
| Disk | 40 GB free minimum; models are 25 to 35 GB each. A fast NVMe SSD helps. |
| Processor | x64 with AVX2 |

Only a Windows or Linux PC with an RTX 50-series card can host, because Basalt runs only on NVIDIA Blackwell GPUs. Every other Windows, Mac or Linux computer installs as a **client** that uses a host PC on your home network, or cloud AI. Phone apps come later.

## How it's built

A [Tauri 2](https://tauri.app) app: a small Rust core handles downloads, verification and starting Basalt, and a React + TypeScript interface draws the screens. The installer is expected to be around 10 MB and to use little memory, leaving room for the models. Details: [docs/PLAN.md](docs/PLAN.md). Logo, colours and type: [docs/BRAND.md](docs/BRAND.md).

## Documentation

User guides will be published at [docs.tuvima.com/products/onyx-studio](https://docs.tuvima.com/products/onyx-studio/).

## Building from source

You need Node 22 with pnpm, Rust (stable), and on Linux the WebKitGTK 4.1 development packages.

```sh
pnpm install
pnpm fetch-uv "$(rustc -vV | sed -n 's/^host: //p')"   # bundled uv, checked against its SHA-256
pnpm tauri dev                                         # run the app
pnpm lint && pnpm test && cargo test --workspace       # checks
pnpm tauri build                                       # installers for this platform
```

`pnpm dev` alone opens the screens in a browser with sample data, handy for design work. How the code is organised: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). How releases are made: [docs/RELEASING.md](docs/RELEASING.md) (in short: `pnpm release patch` in a pull request, then merge).

## Contributing

Contributions are welcome, whether code, testing on your hardware, docs or translations. The short version:

1. Read [CONTRIBUTING.md](CONTRIBUTING.md) and the work packets in [docs/PLAN.md](docs/PLAN.md#work-packets-for-claude-code).
2. Pick an open issue or packet and say you're on it.
3. Keep to the packet's files, add tests for its done check, and run `pnpm lint`, `pnpm test` and `cargo test` before opening a pull request.
4. If users will see the change, tick the docs box in the pull request template and update [Tuvima Docs](https://github.com/Tuvima/tuvima-docs).

Plain language matters as much as code here: every screen should make sense to someone who has never run AI locally.

## Security

Basalt downloads are verified with minisign and SHA-256 before use, API keys live only in your operating system's secure store, and nothing is sent anywhere you didn't connect. Report security problems privately as described in [SECURITY.md](SECURITY.md).

## Licence

Onyx Studio is released under the [MIT License](LICENSE), the same licence as Basalt. It downloads Basalt, NVIDIA cuBLAS and AI models from their publishers under their own licences; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Onyx Studio is an independent project and is not affiliated with or endorsed by the Basalt project, NVIDIA, LM Studio or Unsloth.
