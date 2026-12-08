# PoE 2 Campaign Overlay

**[Download the Windows x64 beta](https://github.com/OptimumAF/poe2-campaign-overlay/releases/download/v0.2.0-beta.1/PoE2-Campaign-Overlay-v0.2.0-beta.1-Windows-x64-Setup.exe)** · [Beta release, portable ZIP, and checksums](https://github.com/OptimumAF/poe2-campaign-overlay/releases/tag/v0.2.0-beta.1) · [Stable release](https://github.com/OptimumAF/poe2-campaign-overlay/releases/latest)

A Windows companion that follows your PoE 2 campaign, tracks permanent rewards per character, and helps you review gear, builds, and crafting targets. The campaign guide covers Early Access 0.5.5 Acts 1–4, with a checklist for rewards in the Interludes. Full Release routing is provisional. [Campaign coverage](docs/campaign-coverage.md)

[![The campaign overlay at the top of the screen in Clearfell Encampment](docs/screenshots/campaign-hud.jpg)](docs/screenshots/campaign-hud.jpg)

## Features

| Feature | What you can do |
| --- | --- |
| Campaign guide | Follow zones from the game log, browse with **[** and **]**, hover over objectives for context, and pin a step before taking a detour. **Resume route** returns you to the pinned step. |
| Permanent Rewards | Keep separate checklists for your characters. Recognized reward grants are checked automatically, and unconfirmed rewards can be checked by hand. |
| Overlay Settings | Adjust the backdrop and opacity, lock objective rows for click-through, and see the watched log, last zone, and active checklist. **Preview overlay** lets you try placement and hotkeys from the desktop. |
| Campaign Edition and Saved Progress | Choose a route and local profile, preview a character migration, and review saved checkmarks that could not be matched. [Campaign editions](docs/campaign-editions.md) |
| Build Guidance and Quest Choices | Connect a PoB2 build, add it to the in-game Build Planner or save a `.build` copy, and save quest choices per build. Optional beta screen guidance adds manual scans for supported skill and passive-tree screens. |
| Character Review | Watch a character’s PoB2 save, see the current area level, and get gear and support suggestions focused on **Low damage** or **Taking too much damage**. [Character Review](docs/character-review.md) |
| Smart Rolling | Build a target from the offline starter catalog, exact custom entries, and minimum rolls. Preview a copied item or the Check banner and export a compatible stash or vendor search. Manual Check and Roll shortcuts start disabled. [Smart Rolling](docs/craft-check.md) |
| Item Tools | Inspect a copied item, compare gear, check Waystones and Tablets against saved rules, trace a local loot filter, review Spirit reservation, and prepare trade briefs or SSF wish lists. Search and favorite tools and pin one result to the campaign HUD. [Item Tools](docs/item-tools.md) |

## Screenshots

| Permanent Rewards | Smart Rolling | Item Tools |
| --- | --- | --- |
| [![Permanent Rewards with an example Ranger checklist](docs/screenshots/permanent-rewards.jpg)](docs/screenshots/permanent-rewards.jpg) | [![Smart Rolling matching 26 percent Attack Speed on a sample item](docs/screenshots/smart-rolling.jpg)](docs/screenshots/smart-rolling.jpg) | [![The searchable Item Tools hub with Inspect Item selected](docs/screenshots/item-tools.jpg)](docs/screenshots/item-tools.jpg) |

The settings screenshots use synthetic character and item data. The gameplay image is cropped from the live client.

## Install and play

1. Run the Windows x64 installer and choose a writable folder, including a folder on your games drive. Setup installs for your Windows user. For the portable ZIP, extract it to a writable folder and run **Campaign Overlay.exe**.
2. Open **Campaign Overlay** from Start and launch PoE 2 in windowed or borderless mode. The app checks Steam libraries and the standard standalone location for the log. If it shows **Game log not found**, select **Find Client.txt** and choose `logs/Client.txt` in your game folder. **Waiting for PoE 2** means the log is readable.
3. Enter a character to start tracking. Hover over the overlay header for settings, tracking, and lock controls. Open **Permanent Rewards** or **Item Tools** from Settings or Start.

The app runs on Windows 10 22H2 or Windows 11 with x64 compatibility. Players can use campaign tracking and Smart Rolling’s starter catalog without Git, Rust, a terminal, or PoB2. Character Review and build guidance use PoB2 data.

## Updates and privacy

Close the overlay before updating and choose the same folder. Setup reads existing settings and progress beside the executable. Uninstall removes the application and its Start menu entries while leaving player saves in the install folder.

The overlay reads the English game log for zones, character identity when available, and recognized reward grants. It saves progress locally and has no telemetry or game account login. Optional build screen scans are requested manually and keep screen pixels in memory. Item Tools can read a copied item on request. Use synthetic logs, names, and build examples when filing issues. [Build Planner format](https://www.pathofexile.com/developer/docs)

## Windows signing

The beta is unsigned. Windows may show **Unknown publisher** or a Microsoft Defender SmartScreen prompt. Download it from this repository’s release page and compare its SHA-256 with the checksum file.

This is an independent community project. Path of Exile 2 gameplay imagery belongs to Grinding Gear Games. The project is not affiliated with or endorsed by Grinding Gear Games. [GGG developer guidelines](https://www.pathofexile.com/developer/docs)

## Develop and contribute

[Contribution guide](CONTRIBUTING.md) · [MIT license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.md)

The bundled route lives in `routes/poe2-early-access.json`. On Windows, run `cargo test --locked` with the pinned Rust toolchain. Maintainers can build the installer and portable ZIP locally with [the Windows packaging script](packaging/Build-Release.ps1).
