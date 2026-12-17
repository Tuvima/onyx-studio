<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/onyx-studio-wordmark-on-dark.svg">
    <img src="assets/brand/onyx-studio-wordmark-on-light.svg" alt="Onyx Studio" width="420">
  </picture>
</p>

# Onyx Studio

**One-click Basalt for RTX 50-series PCs.** Onyx Studio is a free, open-source desktop app that installs the [Basalt](https://github.com/jesdga95/basalt) inference engine for your NVIDIA GPU, shows which AI models fit your PC, downloads them, and lets you chat with them, in the spirit of LM Studio and Unsloth Studio.

> **Status: planned.** Nothing is built yet. The build plan is in [docs/PLAN.md](docs/PLAN.md). Follow along, open an issue, or pick up a work packet.

## Why

Basalt is one of the fastest ways to run large AI models such as Qwen4-35B-A3B on a single RTX 50-series card (about 200 tokens per second on an RTX 5080 in testing). Setting it up today means downloading releases, installing Python tools and math libraries, and writing config files by hand. Onyx Studio does all of that for you.

## What it will do

- **Guided install.** Checks your GPU, driver, RAM and disk; downloads and verifies the official Basalt release; sets up Python and NVIDIA cuBLAS; runs Basalt's own health check. No terminal, no admin rights, no full CUDA toolkit.
- **Model library.** Lists every published Basalt model with an honest badge: *Fits on GPU*, *Runs with RAM help* or *Won't run*, using Basalt's own memory planner. Downloads resume if interrupted.
- **One-button start.** Picks fast, safe settings for your hardware, starts Basalt and shows loading progress.
- **Chat.** Streaming replies, saved conversations, image input, reasoning on or off.
- **Dashboard.** Live speed, and where the model sits across your GPU, RAM and SSD.
- **Connect other apps.** Basalt speaks the OpenAI and Anthropic APIs, so tools such as Claude Code, Cursor or your own apps can use it.

## Requirements

| | Needed |
| --- | --- |
| GPU | NVIDIA RTX 50-series (Blackwell). Other GPUs can't run Basalt. |
| Driver | NVIDIA driver 580 or newer |
| System | Windows 10 (1903) or 11, x64; or Linux x64 with glibc 2.38+ (for example Ubuntu 24.04). Arm64 later. |
| RAM | 32 GB recommended for 35B-class models |
| Disk | 60 GB free or more; models are 25 to 35 GB each. A fast NVMe SSD helps. |

macOS is not supported, because Basalt runs only on NVIDIA Blackwell GPUs.

## How it's built

A [Tauri 2](https://tauri.app) app: a small Rust core handles downloads, verification and starting Basalt, and a React + TypeScript interface draws the screens. The installer is expected to be around 10 MB and to use little memory, leaving room for the models. Details: [docs/PLAN.md](docs/PLAN.md). Logo, colours and type: [docs/BRAND.md](docs/BRAND.md).

## Documentation

User guides will be published at [docs.tuvima.com/products/onyx-studio](https://docs.tuvima.com/products/onyx-studio/).

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

## Licence

Onyx Studio is released under the [MIT License](LICENSE), the same licence as Basalt. It downloads Basalt, NVIDIA cuBLAS and AI models from their publishers under their own licences; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Onyx Studio is an independent project and is not affiliated with or endorsed by the Basalt project, NVIDIA, LM Studio or Unsloth.
