# Third-party notices

Onyx Studio is licensed under the [MIT License](https://github.com/Tuvima/onyx-studio/blob/main/LICENSE). It installs and runs software made by other people. This page lists that software, its licence, and whether Onyx Studio **downloads** it for you at setup (the file comes from the original publisher, unchanged) or **bundles** it (the file ships inside the Onyx Studio installer).

Onyx Studio is an independent project. It is not made by, endorsed by or affiliated with the Basalt project, NVIDIA, Astral, Hugging Face, LM Studio or Unsloth. Product names belong to their owners.

## Software Onyx Studio installs or ships

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| [Basalt](https://github.com/jesdga95/basalt) inference engine | Jesús Gulfo and contributors | MIT | Downloaded from Basalt's official GitHub releases; the signature and SHA-256 are checked before use. Basalt's own `LICENSE` and `THIRD_PARTY_LICENSES` files are kept with it. |
| Basalt's Python packages (`uv.lock`) | Various | Listed in Basalt's `THIRD_PARTY_LICENSES` | Downloaded from PyPI by uv, as Basalt's lock file pins them |
| [uv](https://github.com/astral-sh/uv) | Astral Software Inc. | MIT or Apache-2.0 | Bundled with the app (version 0.13.17, downloaded and checked by SHA-256 at build time by `scripts/fetch-uv.mjs`) to set up Python |
| Python 3.12 | Python Software Foundation | PSF License | Downloaded by uv when the computer has no suitable Python |
| [Inter](https://github.com/rsms/inter) font | Rasmus Andersson and the Inter project authors | SIL Open Font License 1.1 ([notice](https://github.com/Tuvima/onyx-studio/blob/main/assets/fonts/Inter-OFL.txt)) | Bundled, for all interface text |
| [Tuvima Sans](https://github.com/Tuvima/onyx-studio/blob/main/assets/fonts/TuvimaSans-OFL.txt) font, based on [Montserrat](https://github.com/JulietaUla/Montserrat) | The Montserrat Project Authors; modified by Tuvima | SIL Open Font License 1.1 | Used only in the logo files, as outlines; the font file is kept for redrawing them |
| NVIDIA cuBLAS 13 (`nvidia-cublas` package) | NVIDIA Corporation | NVIDIA Software License Agreement | Downloaded from PyPI on the user's computer. Onyx Studio does not redistribute it. By installing it, you accept NVIDIA's licence terms. |
| [FFmpeg](https://ffmpeg.org) shared libraries (only when you turn on video) | The FFmpeg developers | LGPL 2.1 or later (Onyx Studio fetches an LGPL build) | Downloaded from a public FFmpeg build at your request and placed next to Basalt; not redistributed |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) speech recognition, through the [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) Rust binding | Georgi Gerganov and contributors (whisper.cpp); the whisper-rs authors | MIT (whisper.cpp); Unlicense, a public-domain dedication (whisper-rs) | Compiled into the app (computers only; CPU, no CUDA toolkit needed). It turns your speech into text on your computer; nothing is sent to the cloud. |
| Whisper "base" speech model (`ggml-base.bin`, about 148 MB) | OpenAI (model), converted by the whisper.cpp project | MIT | Downloaded from Hugging Face the first time you use the microphone button; its SHA-256 is checked before it is used. |

If a future version bundles Basalt in the installer instead of downloading it, that version must include Basalt's `LICENSE` and `THIRD_PARTY_LICENSES` unchanged, as the MIT License requires.

## Python for the code sandbox (P42, release 0.6)

The "Run Python code" tool runs the AI's code in [Pyodide](https://github.com/pyodide/pyodide) (Python compiled to WebAssembly) inside an isolated worker. Pyodide 314.0.8 and the packages below are **bundled** in the installer (about 30 MB), fetched at build time by `scripts/fetch-pyodide.mjs` from Pyodide's official GitHub release and checked against a pinned SHA-256 (the release archive, then each wheel against the release's own lock file). Nothing is downloaded when the app runs.

**Licence compatibility.** Pyodide is under the Mozilla Public License 2.0, a file-level ("weak") copyleft licence. It allows shipping the unmodified files next to MIT-licensed code, provided the notice and a pointer to the source are kept. Onyx Studio ships Pyodide's files **unmodified** and as separate files (`public/pyodide/`, never merged into Onyx Studio's own code), keeps the notice in `pyodide/NOTICE.txt` inside the app, and the source is at <https://github.com/pyodide/pyodide/tree/314.0.8>. No GPL or other strong-copyleft component is bundled; each package keeps its own licence file inside its wheel (`*.dist-info`).

| Component | Version | Licence |
| --- | --- | --- |
| [Pyodide](https://github.com/pyodide/pyodide) (runtime, `pyodide.mjs`, `pyodide.asm.*`) | 314.0.8 | MPL-2.0 (includes CPython under the PSF License and Emscripten under MIT/UIUC) |
| Python standard library (`python_stdlib.zip`) | 3.14.2 | PSF License |
| [NumPy](https://numpy.org) | 2.4.6 | BSD-3-Clause (with 0BSD, MIT, Zlib, CC0-1.0 parts) |
| [pandas](https://pandas.pydata.org) | 3.0.2 | BSD-3-Clause |
| [Matplotlib](https://matplotlib.org) (with DejaVu and STIX fonts) | 3.10.8 | Matplotlib licence (PSF-based, BSD-compatible); DejaVu fonts (free licence), STIX fonts (SIL OFL 1.1) |
| contourpy | 1.3.3 | BSD-3-Clause |
| cycler | 0.12.1 | BSD-3-Clause |
| fonttools | 4.62.1 | MIT |
| kiwisolver | 1.5.0 | BSD-3-Clause |
| packaging | 26.1 | Apache-2.0 or BSD-2-Clause |
| Pillow | 12.2.0 | MIT-CMU (HPND) |
| pyparsing | 3.3.2 | MIT |
| python-dateutil | 2.9.0.post0 | Apache-2.0 or BSD-3-Clause |
| pytz | 2026.1.post1 | MIT |
| six | 1.17.0 | MIT |

## AI models

Models are downloaded from Hugging Face at your request. Each model has its own licence (for example, Qwen models are released under Apache-2.0), shown on its model page. You are responsible for following the licence of each model you download. Onyx Studio does not host or redistribute models.

## Libraries used to build the app

The desktop app is built with Tauri, React and other open-source libraries. Before the first release, this section will list every library and its licence, generated from the project's Rust (`cargo`) and JavaScript (`npm`) dependency lists. Only libraries under licences compatible with MIT are accepted.

The main ones, added with the scaffold:

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| Rust crates and npm packages (MIT/Apache-2.0): Tauri 2 and its plugins, React 19, React Router 7, Vite, Tailwind CSS 4, Vitest, Testing Library, TypeScript, ESLint, typescript-eslint, serde, thiserror, directories, tempfile | Their respective authors (listed in each package) | MIT or Apache-2.0 | Built into the app or used only while building it |

Added with app updates: `tauri-plugin-updater` (Tauri's updater, MIT or Apache-2.0; checks GitHub releases for new versions, verifies each update's signature before installing). The SignPath submit action runs only in release builds and is not part of the app.

Added with the install engine (hardware check, Basalt download, Python and FFmpeg setup):

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| tokio, reqwest (with rustls and aws-lc-rs; aws-lc is ISC/Apache-2.0/MIT/BSD-3-Clause), futures-util, sysinfo, sha2, hmac, hex, flate2, tar, zip (with zopfli, Apache-2.0) | Their respective authors | MIT, Apache-2.0 or ISC | Built into the app |
| minisign-verify | Frank Denis | MIT | Built into the app; checks Basalt's release signature |
| wiremock, minisign (tests only) | Their respective authors | MIT or Apache-2.0 | Used only while testing; not shipped |

Added with the model library, downloads and server control:

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| keyring (with linux-keyutils on Linux, and the native Windows and macOS stores), regex, chrono, libc | Their respective authors | MIT or Apache-2.0 | Built into the app; keyring keeps the Hugging Face token and cloud keys in the operating system's secure store |
| jsonschema (without its network features) | Their respective authors | MIT | Built into the app since the answer format (Settings > Advanced) checks the schema you paste; also used while testing to check generated Basalt configs against Basalt's schema |

Added with MCP connections:

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| windows-sys (Windows only) | Microsoft | MIT or Apache-2.0 | Built into the Windows app; puts the programs of a connection in a Job Object so none outlive it |

Added with chats, cloud providers and other devices:

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| tokio-util, async-trait, base64, rand | Their respective authors | MIT or Apache-2.0 | Built into the app; stops answers on request, encodes pictures and files for models, makes pairing codes and device keys |
| axum, axum-server, rustls (with aws-lc-rs), rustls-pki-types | Their respective authors | MIT, Apache-2.0 or ISC | Built into the app; the secure HTTPS server other devices connect to, and the client check that pins the host's certificate |
| rcgen | Their respective authors | MIT or Apache-2.0 | Built into the app; makes the sharing certificate on this PC |
| mdns-sd | Their respective authors | MIT or Apache-2.0 | Built into the app; lets devices find this PC on the home network (`_onyxstudio._tcp`) |
| tokio `test-util` feature (tests only) | The Tokio authors | MIT | Used only while testing; not shipped |

Added with the screens (chat, projects and shared components):

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| zustand, @tanstack/react-query, react-markdown, remark-gfm, rehype-highlight (with highlight.js, BSD-3-Clause), lucide-react (ISC) | Their respective authors | MIT, ISC or BSD-3-Clause | Built into the app |

Added with the phone apps (Android and iOS):

| Component | Publisher | Licence | How Onyx Studio gets it |
| --- | --- | --- | --- |
| tauri-plugin-barcode-scanner and @tauri-apps/plugin-barcode-scanner | The Tauri Programme within the Commons Conservancy | MIT or Apache-2.0 | Built into the phone apps only; reads the pairing QR code with the camera |
| qrcode (Rust) | kennytm and contributors | MIT or Apache-2.0 | Built into the app; draws the pairing QR code on the PC's Settings, then Devices |
| android-native-keyring-store, keyring-core (and the jni and ndk-context crates they use) | Open Source Cooperative, André Puel, Dan Brotsky and contributors | MIT or Apache-2.0 | Built into the Android app only; keeps device keys and cloud keys in the Android Keystore (encrypted, in the app's private storage). On iOS the existing keyring crate uses the iOS Keychain |
| Android Gradle plugin, Kotlin and AndroidX (from the project Tauri generates) | Google and JetBrains | Apache-2.0 | Used only while building the Android app; AndroidX libraries are included in the APK |

Added with MCP connections and exact answer formats: no new library for MCP (Onyx Studio talks to connections with its own small client; the official Rust SDK `rmcp` is Apache-2.0 only and was not used). `jsonschema` (MIT) moved from tests-only to the app, listed above.

Added with server mode and the `onyx` command (P40, P41): no new library. The command-line tool is hand-written and uses `reqwest`, `tokio` and `serde_json` that are already listed; the terminal QR code uses `qrcode`'s built-in text drawing; the `signal` feature of the existing `tokio` crate and the `Win32_System_Console` feature of the existing `windows` crate (both MIT or Apache-2.0) are switched on. On Windows, `windows-registry` (Microsoft, MIT or Apache-2.0; already in the build through `reqwest`) is now used directly to change the user's PATH without losing letters.

Added with the Python sandbox (P42): Pyodide and its packages (above). On Linux, `webkit2gtk` (the Rust bindings to WebKitGTK, MIT; already in the build through Tauri) is now used directly to let the sandbox page read its own files.

`jsonschema` also brings in `unicode-general-category` (Apache-2.0), a small table of Unicode character categories used by its pattern matching. It is Apache-2.0 only, which is compatible with this project's licence rules.
