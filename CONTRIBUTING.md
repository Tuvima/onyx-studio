# Contributing to Onyx Studio

Thanks for helping. Onyx Studio is at the planning stage: the build plan is in [docs/PLAN.md](https://github.com/Tuvima/onyx-studio/blob/main/docs/PLAN.md), split into small work packets.

## Before you start

- Read [docs/PLAN.md](https://github.com/Tuvima/onyx-studio/blob/main/docs/PLAN.md) and pick one work packet. Keep a pull request to that packet's files.
- You need an NVIDIA RTX 50-series GPU to test anything that runs Basalt. Work on the interface, downloads and settings can be done without one.

## Make a change

1. Fork the repository and create a branch.
2. Make the change, with tests for the packet's "done when" check.
3. Run the checks: `pnpm lint`, `pnpm test`, and `cargo test` in `src-tauri/`.
4. Open a pull request and fill in the template, including the documentation box.

## Ground rules

- Onyx Studio manages Basalt from the outside: official releases, Basalt's command line, its config file and its HTTP API. Changes that patch or fork Basalt are not accepted.
- Every download is verified before use.
- No telemetry, analytics or calls to services other than GitHub releases, Hugging Face, PyPI (through uv) and the local Basalt server.
- New dependencies must use a licence compatible with MIT and be listed in [THIRD-PARTY-NOTICES.md](https://github.com/Tuvima/onyx-studio/blob/main/THIRD-PARTY-NOTICES.md).
- Interface text uses plain words. Technical detail goes behind "Show details".

## Documentation

User documentation lives in the [Tuvima documentation repository](https://github.com/Tuvima/tuvima-docs) under `content/products/onyx-studio/` and is published at [docs.tuvima.com](https://docs.tuvima.com/products/onyx-studio/). A change that alters what users see comes with a matching documentation change there.

## Licence

By contributing, you agree that your contribution is licensed under the [MIT License](https://github.com/Tuvima/onyx-studio/blob/main/LICENSE).
