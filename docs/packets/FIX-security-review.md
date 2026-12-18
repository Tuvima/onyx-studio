# Fixes from the independent security review (2026-12-17)

Worker: Sonnet, medium effort. Read CLAUDE.md and docs/ARCHITECTURE.md. Fix each item with a test that fails before the fix and passes after. Keep changes minimal and in the files named (plus their tests). Do not commit.

## High
**H1. A paired device can make the host read any file.** `crates/core/src/chats.rs` `save_chat` stores message parts as sent; `file_part` reads `chats_dir.join(rel)`, so an absolute path or `..` escapes.
- `save_chat`: keep the stored messages' Image/Document parts as they were on disk for existing messages; for any part in the incoming chat, accept a `file` only if it is a relative path of the form `attachments/<chat.id>/<name>` with no `..`, `\`, `:`, leading `/`, or empty segments. Otherwise return `OnyxError::Invalid` with a plain message.
- `file_part`: canonicalize the joined path and refuse anything outside the canonicalized chats dir.
- Tests: absolute path, `..` path, Windows-style `C:\x`, and a valid attachment.

## Medium
**M1. Removed device keeps its event stream.** `remote.rs` `events_handler`: carry the device id into the stream; at least every 5 s and before each event, re-check the device is still listed and within device hours; end the stream otherwise. Fix the `remove_device` comment. Test: remove a device while its stream is open → stream ends within the check interval.

**M2. Pairing can be relayed by another machine.** Bind the code to the certificate the client actually sees: the client sends `proof = hex(HMAC-SHA256(key = code, msg = fingerprint_seen))` instead of the bare code (keep `code` out of the request); the host computes the same with its own fingerprint and accepts only on match (constant-time compare). A man in the middle presenting its own certificate can't produce a proof the real host accepts. Also: when mDNS advertises `fp`, the client checks it equals the fingerprint seen and refuses on mismatch. Return the fingerprint to the UI in the pairing result (already shown in Settings). Tests: proof with the wrong fingerprint is refused; correct proof pairs.

**M3. Paired devices could spend the host's cloud keys.** Add a host setting `allow_devices_cloud: bool` (default false) stored with the sharing settings and exposed in `SharingStatus` + a setter command `set_devices_cloud(allowed)`; in `dispatch`, `send_message` for a chat whose provider isn't `local` returns a plain error ("This PC's owner hasn't allowed other devices to use its cloud models.") unless allowed. Also `list_cloud_models`/`list_providers` from a device return empty when not allowed. Add the switch to src/app/settings/DevicesTab.tsx ("Let paired devices use my cloud models (paid)") and the API function in src/lib/api. Tests in core for the gate.

**M4. Moving the models folder onto itself deletes models.** `download.rs` move: create `new` first, `canonicalize` both, refuse if equal or either is inside the other. Before copying record each source file's size; after copying compare the destination size to the recorded size (and that it's > 0 when the source was); only then delete the source. Test with a symlinked alias (Unix) and a case-variant path when the filesystem is case-insensitive (skip if not).

**M5. Moving models forgets a custom Basalt folder.** `src-tauri/src/commands.rs` around the move: save with `onyx_core::paths::save_locations(&loc.app, &loc.basalt, &new)` instead of rewriting the file with only `models`.

**M6. uv and FFmpeg checksums only catch damage.**
- Pin uv: next to `UV_VERSION` in `crates/core/src/runtime.rs` add a table of SHA-256 per target for uv 0.13.17 (x86_64-pc-windows-msvc .zip, aarch64-pc-windows-msvc .zip, x86_64-unknown-linux-gnu .tar.gz, aarch64-unknown-linux-gnu .tar.gz, aarch64-apple-darwin .tar.gz, x86_64-apple-darwin .tar.gz). Get the values from the published `.sha256` files at https://github.com/astral-sh/uv/releases/download/0.13.17/ (reachable), and cross-check the Linux x64 value by downloading the archive and hashing it yourself. Verify against the pinned value (the downloaded `.sha256` file is then unnecessary). Same table in `scripts/fetch-uv.mjs`. Remove the PATH fallback from `find_uv` (keep sidecar and the app's own tools folder).
- FFmpeg: stop using the moving `latest` tag. Pin one dated BtbN autobuild release tag (pick the newest one listed via `https://github.com/BtbN/FFmpeg-Builds/releases` assets reachable through github.com downloads; if the API is blocked, use a known `autobuild-YYYY-MM-DD-HH-MM` tag you can download) and its exact `win64-lgpl-shared-8.0` and `winarm64` asset names with SHA-256 constants you computed from the downloaded files. If you cannot download them here, leave FFmpeg on checksum-from-release but add a clear TODO in media.rs and list it under "not done".

## Low
- **L1** `remote.rs`: after 3 wrong pairing proofs, clear the pending pairing (user must press "Add a device" again). Test.
- **L2** `src-tauri/src/commands.rs` remote events forwarder: only re-emit event names starting with `onyx://`.
- **L3** `commands.rs` dispatch comment: correct it to list what devices can do (including the deletes they're allowed).
- **L4** `media.rs` `extract_dlls`: only accept file names matching `^(av|sw|postproc)[A-Za-z0-9_.-]*\.dll$` with no `:`, `/` or `\`.
- **L5** `download.rs`: an existing file of the right size is hashed once before being treated as done; record verified files in downloads.json so it isn't re-hashed every start.
- **L6** `server.rs`: delete the api-key file on the first health response of any state, and when spawning fails; before writing, remove any existing file so the 0600 mode always applies.

## Done when
All new tests pass; `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm lint`, `pnpm test`, `pnpm build` pass. Report per item: fixed (with test name) or not done (why).
