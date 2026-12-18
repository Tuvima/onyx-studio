# Releasing Onyx Studio

Releases are built by `.github/workflows/release.yml`. It builds the installers for Windows (x64), Linux (x64), and macOS (Apple silicon and Intel), then attaches them to a **draft** GitHub release. Nothing goes public until you publish the draft.

## Cutting a release

1. **Pick the version**, for example `0.2.0`. Change it in all three places, and keep them the same:
   - `Cargo.toml` (the `[workspace.package]` `version` line)
   - `package.json` (`version`)
   - `src-tauri/tauri.conf.json` (`version`)
2. **Merge the change** to the main branch once checks pass.
3. **Tag the commit** and push the tag:
   ```
   git tag v0.2.0
   git push origin v0.2.0
   ```
   The tag push starts the release workflow. You can also start it by hand from the Actions tab (**Release → Run workflow**); the release is then named after the version in `tauri.conf.json`.
4. **Wait for the four build jobs** to finish (about 10 to 20 minutes). Each one adds its installers to the draft.
5. **Check the draft** on the Releases page:
   - It has the Windows installers (`.msi`, `.exe`), the Linux packages (`.AppImage`, `.deb`), and the macOS disk images (`.dmg`, one per Mac type).
   - Install at least one of them on a clean machine and open the app.
   - Read the release notes and fix the text if needed.
6. **Publish** the draft. Until you do, nobody outside the team can download it.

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

Both need secrets added to the repository's Actions settings. The release workflow does not reference them yet, so add them to `release.yml` at the same time as the signing setup.
