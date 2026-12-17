# Onyx Studio

Desktop app (Tauri 2 + React/TypeScript) that installs and runs the Basalt inference engine
for NVIDIA RTX 50-series GPUs: guided install, model library, chat, dashboard.
Full plan and work packets: docs/PLAN.md. Locked screen specs (when added): docs/SPEC-screens/.
User docs: Tuvima/tuvima-docs, content/products/onyx-studio/.

## Rules
- Manage Basalt from the outside only: official releases, its CLI, config v2, HTTP API.
  Never patch or fork Basalt.
- Verify every Basalt download: minisign signature on release.json, then SHA-256.
- Never require admin rights or the full CUDA toolkit. cuBLAS comes from the
  nvidia-cublas 13 wheel via the bundled uv.
- No network calls except GitHub releases, Hugging Face, PyPI (via uv) and the local Basalt server.
  No telemetry.
- Plain-language UI text; technical detail behind "Show details".
- Stream chat with batched renders (~50 ms), never one render per token.
- Look: dark stone greys with one orange accent (ember-500 #ff7900, dark text on it).
  Tokens, logo files and accent rules: docs/BRAND.md. Never invent new accent colours.
- New dependencies: MIT-compatible licence only, listed in THIRD-PARTY-NOTICES.md.

## Work style
- Work one packet at a time (docs/PLAN.md, Work packets). Touch only its listed files.
- Out-of-scope needs: stop and write them under "Spec questions" in the PR description.
- Every packet adds tests for its done check. Run `pnpm lint`, `pnpm test`, `cargo test`.
- A change users can see needs a matching tuvima-docs change (PR template box).
- The product owner (Shy) is not a developer: explain trade-offs in product terms
  (performance, reliability, privacy, ease of use) and end plans and finished work
  with a Plain English Summary.

## Commands (once scaffolded in P0)
- Dev: `pnpm tauri dev`
- Build: `pnpm tauri build`
- Rust tests: `cd src-tauri && cargo test`

## Reference machine
Windows 11, RTX 5080 16 GB, 31 GB RAM, Basalt v0.8.0, Qwen4-35B-A3B NVFP4:
~200 tok/s with kv int8, 131072 ctx, mtp, vision dynamic, mmap-experts.
