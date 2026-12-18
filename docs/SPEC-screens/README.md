# Locked screen specs

HTML mockups of the main screens, agreed with the product owner on 2026-12-17. They are the spec for the screen packets: layout, wording, colours and behaviour. Build the real screens to match them; ask before changing them.

They were made in a design tool and load a small runtime (`support.js`) that is not in this repo, so open them as reference, not as working pages. Read the markup and the `Component` script at the bottom of each file for the states and data shown.

| File | Screen |
| --- | --- |
| `Main.dc.html` | Setup step 2: check this PC (host or client). **Superseded: the wizard was removed, see below** |
| `Setup-Locations.dc.html` | Setup step 3: where things go, start with Windows. **Superseded: folders now live in Settings › Computer** |
| `Setup-Goals.dc.html` | Setup steps 4 and 5: goals and recommended model. **Superseded: the wizard was removed** |
| `Client-Connect.dc.html` | Client: connect to a host PC, or use cloud AI |
| `Chat.dc.html` | Chat with projects sidebar and the model picker (On this PC, Get models, Cloud) |
| `Projects.dc.html` | A project: chats, instructions, files, starting model |
| `Models.dc.html` | Models list with filters |
| `Model-Sources.dc.html` | Settings: add from a link, Hugging Face token, sources |
| `Settings.dc.html` | Settings: Simple and Advanced with memory guard rail |
| `Settings-Power.dc.html` | Settings: when it runs (start with OS, idle, hours, phone) |
| `Dashboard.dc.html` | Dashboard: speed, memory, placement |
| `Phone-Chat.dc.html` | Phone app (later): chat, 390 px wide |

## Changed after the MVP: setup wizard removed (Shy, 2026-12-17)

After the first real install the product owner asked to take the whole setup wizard out (packet P27). The three setup mockups above are kept for history only.

- **First launch, no wizard.** The PC check runs silently. A host PC (and a limited host) opens straight on the Models screen; a client opens on Connect (find a host PC or add a cloud model) and goes there on each start until it has connected. An install that finished the old setup opens normally on Chat.
- **The engine installs by itself.** On a host's first launch the Basalt engine (with uv, Python and cuBLAS) installs in the background. A slim banner at the top shows "Getting the AI engine ready… 45% · Show details", survives a restart (it carries on), and shows errors as a plain message with one "Try again" button. A model can be downloaded meanwhile; chatting waits for both the engine and a model.
- **Folders.** No folder step. Defaults: on Windows, when the user can write to the folder the app was installed in, `<install folder>\data`, `\basalt` and `\models`; otherwise (and on Linux and macOS) the old per-user folders. An existing install keeps its old folders. The Basalt and Models folders are changed in Settings › Computer, which also shows each folder's drive and speed. Start with Windows and idle settings use their defaults and live in Settings.
- **Models screen is the home screen**, in three columns at desktop width (app sidebar, a 360 px model list, the selected model's page). The list has tabs "Discover" and "On this PC", a search box, and chips "Fits my PC · Sees images · Watches videos · Long documents"; rows show a letter tile from the maker's initial (no logos), the name, a one-line description, size, a short fit label ("Full speed", "RAM help") and "● Downloaded" for models on this PC. The page shows chips for this PC (graphics card and memory, RAM total and free, models drive free), the tile, name, a "Best fit for this PC" badge and maker · parameters; a Download card (version select defaulting to the recommended pack with its size, a fit pill with a one-sentence note, then either "Download 34.4 GB", or inline progress "12.3 of 18.4 GB · 48 MB/s · about 2 minutes left · file 2 of 3" with "Keeps going in the background, even if you close this window" and Pause and Cancel, or "Start chat"); "What it can do" (description and chips); and collapsed "Technical details". First launch is this same screen with the engine banner above it, nothing downloaded and the best-fit model selected. Below 900 px the list and the page stack: list first, the model as its own view with a Back button.
- **Downloads never trap the user.** The app stays fully usable while a model downloads. A small indicator (count and overall percent) sits at the bottom of the app sidebar, above the running-model card (in the top bar on narrow screens), on every screen, and opens the downloads on the Models screen. Downloads continue when the window is closed to the tray and resume after a restart. A quiet toast says "Qwen4 35B is ready · Start chat" when one finishes.
- **Video.** The FFmpeg download is offered the first time a video is attached in chat.
- **Uninstall** (Windows .exe, not silent) asks what to remove: downloaded models and the Basalt engine (ticked), chats and settings (unticked). Only files Onyx Studio created are removed. The .msi is dropped; the per-user .exe is the only Windows installer.
