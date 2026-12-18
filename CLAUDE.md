# Onyx Studio

Beginner-friendly app (Tauri 2 + React/TypeScript) that installs and runs the Basalt inference
engine for NVIDIA RTX 50-series GPUs: guided install, model library, automatic settings, chat,
dashboard. First launch checks hardware and picks a role: host (RTX 50-series, Windows/Linux)
or client (any Windows/macOS/Linux computer, using a host on the network or cloud models).
Phone apps later, as clients.
Full plan and work packets: docs/PLAN.md. Locked screen specs (when added): docs/SPEC-screens/.
User docs: Tuvima/tuvima-docs, content/products/onyx-studio/.

## Rules
- Beginner first: every screen speaks plain language, asks about goals not settings,
  recommends an answer and explains why. Errors say what happened plus one fix button.
  Power-user options live in Settings > Advanced, guarded by Basalt's memory planner.
- Screens call only the Onyx API (Tauri commands now, the same calls over the network
  later). No direct file or process access from UI code; layouts responsive down to 390 px.
  This keeps the Mac and phone apps a screens-only job.
- Manage Basalt from the outside only: official releases, its CLI, config v2, HTTP API.
  Never patch or fork Basalt.
- Verify every Basalt download: minisign signature on release.json, then SHA-256.
- Never require admin rights or the full CUDA toolkit. cuBLAS comes from the
  nvidia-cublas 13 wheel via the bundled uv.
- No network calls except GitHub releases, Hugging Face, PyPI (via uv), the FFmpeg download
  (only when the user turns on video), the local Basalt server, and cloud providers the user
  connected with their own key. No telemetry, no Onyx server in between.
- Paired devices: pairing sends an HMAC proof of the code bound to the host's certificate fingerprint,
  never the code. A device can use this PC's cloud models only if the owner turned that on
  (off by default). Chats refer to files only as `attachments/<chat id>/<name>`.
- Downloads of tools are pinned: uv by SHA-256 constants in the code (never from PATH); a model
  folder move never deletes a source until every copy matches its size.
- Cloud models: opt-in, clearly labelled as paid and sending data off the PC; keys only in the
  OS secure store (never files or logs); conversations stored provider-neutral so a chat can
  switch between local and cloud models.
- Plain-language UI text; technical detail behind "Show details".
- Stream chat with batched renders (~50 ms), never one render per token.
- Look: dark stone greys with one orange accent (ember-500 #ff7900, dark text on it).
  Inter for all text (bundled); Tuvima Sans only inside the logo files.
  Tokens, logo files and accent rules: docs/BRAND.md. Never invent new accent colours.
- New dependencies: MIT-compatible licence only, listed in THIRD-PARTY-NOTICES.md.

## Work style
- Work one packet at a time (docs/PLAN.md, Work packets). Touch only its listed files.
- Out-of-scope needs: stop and write them under "Spec questions" in the PR description.
- Every packet adds tests for its done check. Run `pnpm lint`, `pnpm test`, `cargo test`.
- A change to pairing, sharing, downloads or file handling needs a test that fails without it.
- A change users can see needs a matching tuvima-docs change (PR template box).
- The product owner (Shy) is not a developer: explain trade-offs in product terms
  (performance, reliability, privacy, ease of use) and end plans and finished work
  with a Plain English Summary.

## Commands
- First time: `pnpm install`, then `pnpm fetch-uv <host triple>` (bundled uv; see README)
- Dev: `pnpm tauri dev` (app) or `pnpm dev` (screens in a browser with sample data)
- Checks: `pnpm lint`, `pnpm test`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`
- Build: `pnpm tauri build`. Release: `pnpm release patch|minor|major` in a PR; merging to main publishes it (docs/RELEASING.md)
- Structure and command list: docs/ARCHITECTURE.md; packet briefs: docs/packets/

## Reference machine
Windows 11, RTX 5080 16 GB, 31 GB RAM, Basalt v0.8.0, Qwen4-35B-A3B NVFP4:
~200 tok/s with kv int8, 131072 ctx, mtp, vision dynamic, mmap-experts.
