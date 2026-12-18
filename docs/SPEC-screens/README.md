# Locked screen specs

HTML mockups of the main screens, agreed with the product owner on 2026-12-17. They are the spec for the screen packets: layout, wording, colours and behaviour. Build the real screens to match them; ask before changing them.

They were made in a design tool and load a small runtime (`support.js`) that is not in this repo, so open them as reference, not as working pages. Read the markup and the `Component` script at the bottom of each file for the states and data shown.

| File | Screen |
| --- | --- |
| `Main.dc.html` | Setup step 2: check this PC (host or client) |
| `Setup-Locations.dc.html` | Setup step 3: where things go, start with Windows |
| `Setup-Goals.dc.html` | Setup steps 4 and 5: goals and recommended model |
| `Client-Connect.dc.html` | Client: connect to a host PC, or use cloud AI |
| `Chat.dc.html` | Chat with projects sidebar and the model picker (On this PC, Get models, Cloud) |
| `Projects.dc.html` | A project: chats, instructions, files, starting model |
| `Models.dc.html` | Models list with filters |
| `Model-Sources.dc.html` | Settings: add from a link, Hugging Face token, sources |
| `Settings.dc.html` | Settings: Simple and Advanced with memory guard rail |
| `Settings-Power.dc.html` | Settings: when it runs (start with OS, idle, hours, phone) |
| `Dashboard.dc.html` | Dashboard: speed, memory, placement |
| `Phone-Chat.dc.html` | Phone app (later): chat, 390 px wide |
