<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/onyx-studio-wordmark-on-dark.svg">
    <img src="assets/brand/onyx-studio-wordmark-on-light.svg" alt="Onyx Studio" width="420">
  </picture>
</p>

# Onyx Studio

**Run powerful AI models on your own PC, without being a computer expert.** Onyx Studio is a free, open-source app that sets up the [Basalt](https://github.com/jesdga95/basalt) AI engine for you, helps you pick a model for what you want to do, downloads it to a folder you choose, sets every technical option automatically, and lets you chat with it, in the spirit of LM Studio and Unsloth Studio.

> **Status: planned.** Nothing is built yet. The build plan is in [docs/PLAN.md](docs/PLAN.md). Follow along, open an issue, or pick up a work packet.

## Why

Basalt is one of the fastest ways to run large AI models such as Qwen4-35B-A3B on a single RTX 50-series card (about 200 tokens per second on an RTX 5080 in testing). Setting it up today means downloading releases, installing Python tools and math libraries, and writing config files by hand. Onyx Studio does all of that for you.

## What it will do

- **A guided setup in plain words.** A short wizard asks where to keep your models and what you want to do: chat and write, help with code, understand pictures, understand videos, or read long documents. It checks your PC, installs Basalt and everything it needs, and recommends a model that does what you asked and fits your PC. No terminal, no admin rights, no AI jargon.
- **Settings chosen for you.** Onyx Studio sets every Basalt option for your hardware and goals. A Simple view offers three everyday choices; an Advanced view gives power users every Basalt setting, with a warning before saving anything that won't fit.
- **Model library.** Every published Basalt model with an honest badge: *Fits on GPU*, *Runs with RAM help* or *Won't run*. Downloads resume if interrupted; you can see, move and delete models on any drive.
- **Chat.** Streaming replies, saved conversations, pictures, videos and documents, and a choice of how hard the model thinks.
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
| Other computers | Any Windows, Mac or Linux computer can install Onyx Studio as a **client** that uses a host PC on your home network, or cloud AI. Onyx Studio checks the hardware on first launch and picks the right role. Phone apps later. |
| RAM | 16 GB minimum; 32 GB recommended for 35B-class models |
| Disk | 40 GB free minimum; models are 25 to 35 GB each. A fast NVMe SSD helps. |
| Processor | x64 with AVX2 |

Only a Windows or Linux PC with an RTX 50-series card can host, because Basalt runs only on NVIDIA Blackwell GPUs. Every other computer, including Macs, installs as a client.

## How it's built

A [Tauri 2](https://tauri.app) app: a small Rust core handles downloads, verification and starting Basalt, and a React + TypeScript interface draws the screens. The installer is expected to be around 10 MB and to use little memory, leaving room for the models. Details: [docs/PLAN.md](docs/PLAN.md). Logo, colours and type: [docs/BRAND.md](docs/BRAND.md).

## Documentation

User guides will be published at [docs.tuvima.com/products/onyx-studio](https://docs.tuvima.com/products/onyx-studio/).

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

## Licence

Onyx Studio is released under the [MIT License](LICENSE), the same licence as Basalt. It downloads Basalt, NVIDIA cuBLAS and AI models from their publishers under their own licences; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Onyx Studio is an independent project and is not affiliated with or endorsed by the Basalt project, NVIDIA, LM Studio or Unsloth.
