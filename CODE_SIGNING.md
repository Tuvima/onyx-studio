# Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

This page describes how Onyx Studio's Windows installer and app are signed. (The Mac builds are signed and notarised separately, with Tuvima's own Apple Developer ID, by the same automated build.)

## What is signed

- The Windows installer (`Onyx.Studio_<version>_x64-setup.exe`) and the app inside it.
- Nothing else. Linux builds and the downloaded Basalt engine are not signed this way (Basalt has its own signature, which Onyx Studio checks before use).

## How it is signed

- Releases are built **only by GitHub Actions**, from the `main` branch of [Tuvima/onyx-studio](https://github.com/Tuvima/onyx-studio), when a new version is merged. There are no local builds and no manually signed files.
- The build sends the unsigned installer to SignPath, which signs it after the signing request is approved under the project's signing policy.
- After signing, the in-app update signature is made again over the signed file, so the update people receive matches the file they could download.
- The workflow is [`.github/workflows/release.yml`](.github/workflows/release.yml). Signing is switched on by a repository setting and stays off until SignPath approves the project.

## Roles

| Role | Who |
| --- | --- |
| Committers and reviewers | Shy (repository owner) |
| Approvers (approve each signing request) | Shy |

## Privacy

Onyx Studio sends nothing to Tuvima or to SignPath: no telemetry, no accounts, no usage data. The app only contacts GitHub releases (to check for and download updates), Hugging Face (models you choose to download), PyPI through the bundled `uv` (Basalt's Python packages), the FFmpeg download if you turn on video, the Basalt server on your own computer, and cloud AI providers you connect with your own key. The full list is in [CLAUDE.md](CLAUDE.md) under Rules.

## Reporting a problem

If you think a signed file is not what it should be, report it privately as described in [SECURITY.md](SECURITY.md).
