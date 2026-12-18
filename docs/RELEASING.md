# Releasing Onyx Studio

Releases are automatic. `.github/workflows/release.yml` runs on every push to `main` and publishes a release whenever the app version is new.

## Making a release

1. In a branch, raise the version:
   ```
   pnpm release patch     # 0.1.0 -> 0.1.1, for fixes
   pnpm release minor     # 0.1.0 -> 0.2.0, for new features
   pnpm release 1.0.0     # or an exact version
   ```
   This sets the same version in `src-tauri/tauri.conf.json`, `package.json` and `Cargo.toml` (and `Cargo.lock`).
2. Open a pull request with that change (it can be part of a bigger one). Checks and test installers run as usual.
3. **Merge it.** That's all. The release workflow then:
   - checks the three version files agree and that `v<version>` isn't released yet (any other push to `main` stops here and releases nothing)
   - creates a hidden draft release `v<version>` with the install notes and a list of the merged pull requests
   - builds the installers on Windows (x64), Linux (x64) and macOS (Apple silicon and Intel) and attaches them
   - publishes the release, only if every installer built. If any build fails, the draft stays hidden: fix the problem, then re-run the failed jobs from the Actions tab, or delete the draft and merge a fix
4. Versions starting `0.` are marked **pre-release** (early access). From `1.0.0` they are normal releases.

You can also start the workflow by hand: **Actions → Release → Run workflow** on `main`. It does the same version check, so it only releases a version that isn't released yet.

## Things to know

- The installers are **not code-signed yet**. Windows shows a SmartScreen warning ("Windows protected your PC") and macOS Gatekeeper blocks the first open. The release notes explain how to get past both. Testers should be told this.
- Windows installs are **per user** (no administrator password). The first-run web component is downloaded on demand if the PC lacks it.
- Each build downloads the pinned version of uv (see `scripts/fetch-uv.mjs`) and checks its SHA-256 before bundling it. To change the uv version, edit `UV_VERSION` in that script and the version note in `THIRD-PARTY-NOTICES.md`.
- To try a build on your own Linux machine: `pnpm fetch-uv x86_64-unknown-linux-gnu` then `pnpm tauri build --bundles deb,appimage`.

## Signing to-do (before wide release)

| Step | What it needs | What it removes for users |
| --- | --- | --- |
| Windows code signing | A code-signing certificate, or Azure Trusted Signing (recommended, cheaper and no hardware token) | The SmartScreen "Windows protected your PC" warning |
| Apple Developer ID signing and notarisation | An Apple Developer Program membership (paid, yearly), plus the certificate and an app-specific password stored as repository secrets | The macOS "cannot be opened" block on first launch |

Both need secrets added to the repository's Actions settings. The release workflow does not reference them yet: add them to the `build` job in `release.yml` (tauri-action reads the Windows and Apple signing variables) at the same time as the signing setup.
