# PoE 2 Campaign Overlay

**[Download for Windows x64](https://github.com/OptimumAF/poe2-campaign-overlay/releases/download/v0.2.0/PoE2-Campaign-Overlay-v0.2.0-Windows-x64-Setup.exe)** · [Latest release, portable ZIP, and checksums](https://github.com/OptimumAF/poe2-campaign-overlay/releases/latest)

A Windows companion that follows your PoE 2 campaign, tracks permanent rewards per character, and helps you review gear, builds, and crafting targets. The 1.0 guide in this checkout follows all six acts from the Riverbank to the Ziggurat Refuge. [Campaign coverage](docs/campaign-coverage.md)

**Upgrading from Early Access?** Open **Settings → Campaign Edition**, choose **Full Release 1.0**, then preview and save your starting point. Restart the overlay. Your original checklist and route stay available under Early Access. [Profile options](docs/campaign-editions.md)

[![The campaign overlay at the top of the screen in Clearfell Encampment](docs/screenshots/campaign-hud.jpg)](docs/screenshots/campaign-hud.jpg)

## Features

| Feature | What you can do |
| --- | --- |
| Campaign guide | Follow zones from the game log, browse with **[** and **]**, and see the next objective in compact mode. Unlock the overlay to hover over recommendations for context. Pin a step before a detour, use **Resume route** to return, and pick up where you left off when switching characters. |
| Campaign Pace | Compare character and area levels on the HUD. Optionally set a personal pace target or enable the Early Access 0.5.5 kill XP estimate. [Campaign Pace](docs/campaign-pace.md) |
| Run Timer | Time repeat campaigns, compare act splits with comparable personal bests, and export local runs to CSV. [Run Timer](docs/campaign-timer.md) |
| Campaign Guide | Search zones, quest items, NPCs, and rewards offline. Return to the current or pinned objective and reopen the character's session recap. [Campaign Guide](docs/campaign-guide.md) |
| Guide Updates | Preview and apply reviewed campaign corrections between app releases. Restore the previous guide or draft a correction report. [Guide Updates](docs/guide-updates.md) |
| Landmark hints | Reveal terrain cues on four Early Access campaign objectives, with backtracking help if the layout differs or you take a listed wrong exit. [Covered zones](docs/landmarks.md) |
| Boss preparation | Reveal combat cues and retry tips for the first three Early Access act finales, including during a town break. [Encounters and sources](docs/boss-preparation.md) |
| Ascendancy Trials | Plan Sekhemas or Chaos, save your token and retry status, and record claimed points per character. [Ascendancy guide](docs/ascendancy-trials.md) |
| Town Errands | Batch the hand-ins ready in your current town. Save optional vendor searches per character and act or linked build, defer them, and copy the saved text on request. |
| Permanent Rewards | Share per-character reward checks between the guide and checklist. Recognized grants are marked **Detected**. Check other rewards by hand, and record the actual benefit for rewards with a choice. |
| Reward Cleanup | Filter unconfirmed bonuses by act or benefit, review nearby stops and their claim instructions, and pin a trip to the HUD. Defer it to restore the campaign guide and pick it up later. [Coverage and directions](docs/reward-cleanup.md) |
| Route Preferences | Choose Story only, Story and permanent power, or Full guide for each character. Enable Spoiler light separately and reveal a single hint or the current page when you want more detail. |
| Overlay Settings | Adjust the backdrop, opacity, and position, lock the HUD so clicks reach PoE 2 everywhere except its lock icon, and see the watched log, last zone, and active checklist. **Preview overlay** lets you try placement and hotkeys from the desktop. |
| Campaign Edition and Saved Progress | Choose a route and local profile, preview a character migration, and review saved checkmarks that could not be matched. [Campaign editions](docs/campaign-editions.md) |
| Campaign Profiles | Keep separate runs, archive old ones, and restore a previewed backup into a new run. [Campaign profiles](docs/campaign-profiles.md) |
| Build Guidance and Quest Choices | Connect a PoB2 build, add it to the in-game Build Planner or save a `.build` copy, and save quest choices per build. Optional beta screen guidance adds manual scans for supported skill and passive-tree screens. |
| Character Review | Watch a character’s PoB2 save, see the current area level and save freshness, and get gear and support suggestions focused on **Low damage** or **Taking too much damage**. [Character Review](docs/character-review.md) |
| Smart Rolling | Build a target from the offline starter catalog, exact custom entries, and minimum rolls. Preview a copied item or the Check banner and export a compatible stash or vendor search. Open it from Start or Settings. Manual Check and Roll shortcuts start disabled. [Smart Rolling](docs/craft-check.md) |
| Inspect Item and Compare Gear | Inspect a copied item, check if it matches a wanted base, review salvage or disenchant options, or compare it with equipped gear. [Item decision](docs/item-decision.md) |
| Waystone Check, Spirit Check, and Loot Filter Trace | Check Waystones and Tablets against saved thresholds, calculate Spirit headroom per weapon set, and trace which rules match in a local filter. |
| Trade Search | Create search briefs, record comparable asks with their source and date, and keep SSF wanted-item checklists. |
| Protect Wanted Bases | Save exact bases per campaign profile, compare filter strictness, and export a reversible copy with a visible drop style. [Filter protection](docs/filter-protection.md) |
| Craft Eligibility | Check a copied bow for open affix slots, selected tier breakpoints, and compatible Exalted Orb variants. [Craft Eligibility](docs/craft-eligibility.md) |
| Craft Projects | Plan a branching recipe, track the actual item and spend after each attempt, and compare the next attempt with a purchase. SSF projects use materials. [Craft Projects](docs/craft-projects.md) |
| Currency Converter | Convert currency stacks in both directions from saved manual quotes or a selected PoE 2 league’s completed exchange hour. [Currency Converter](docs/currency-converter.md) |
| Item Tools | Find and favorite tools, return to recent tools, and pin one tool result to the campaign HUD. [Item Tools](docs/item-tools.md) |

## Screenshots

| Permanent Rewards | Smart Rolling | Overlay Settings |
| --- | --- | --- |
| [![Permanent Rewards with an example Ranger checklist](docs/screenshots/permanent-rewards.jpg)](docs/screenshots/permanent-rewards.jpg) | [![Smart Rolling matching Attack Speed on a sample item](docs/screenshots/smart-rolling-beta2.png)](docs/screenshots/smart-rolling-beta2.png) | [![Overlay Settings with placement, opacity, preview, and tracking controls](docs/screenshots/overlay-settings.png)](docs/screenshots/overlay-settings.png) |

| Character Review | Compare Gear | Trade Comparables |
| --- | --- | --- |
| [![Character Review with a synthetic Ranger save and gear recommendations](docs/screenshots/character-review.png)](docs/screenshots/character-review.png) | [![Compare Gear showing a bow comparison and damage changes](docs/screenshots/compare-gear.png)](docs/screenshots/compare-gear.png) | [![Trade Comparables showing an example recorded listing above budget](docs/screenshots/trade-comparables.png)](docs/screenshots/trade-comparables.png) |

The tool screenshots use synthetic character, item, and build data. The gameplay screenshots are cropped from the live client, including [the campaign HUD in the Cemetery of the Eternals](docs/screenshots/cemetery-hud.png).

## Install and play

1. Run the Windows x64 installer and choose a writable folder, including a folder on your games drive. Setup installs for your Windows user. For the portable ZIP, extract it to a writable folder and run **Campaign Overlay.exe**.
2. Open **Campaign Overlay** from Start and launch PoE 2 in windowed or borderless mode. The setup window explains whether the log is missing, outdated, or waiting for a supported zone event. Select a detected log and choose **Use selected log**, or select **Find Client.txt** and browse to `logs/Client.txt` in your Steam, standalone, or Epic game folder. [Epic Games installation folders](https://www.epicgames.com/help/c-32735058/c-36403860/a12469649)
3. Enter a character to start tracking. Hover over the overlay header for settings, tracking, and lock controls. Open **Permanent Rewards**, **Item Tools**, or **Smart Rolling** from Settings or Start.
4. Select the lock to play through the HUD. A locked HUD passes the mouse to PoE 2 everywhere except the small lock icon itself, including its header, notices, objectives and pinned result. Hover changes nothing. `[` and `]` still page while PoE 2 has focus. To unlock, click the lock icon once. You can also open **Overlay Settings** from Start, or reopen **Campaign Overlay** from Start (portable: run **Campaign Overlay.exe** again) and choose **Settings**, then clear **Lock HUD** under Overlay & Tracking. **Reset HUD position** on the same page recovers a misplaced HUD. If the HUD covers the boss or monster health bar at the top of the screen, choose **Top-left HUD position** to move it into the top-left corner. It stays there until you choose another position. The lock persists across restarts.

Open **Manual guide** from the setup window to preview an objective without a game log. Drag the header to position the preview, use `[` and `]` to browse, and press Esc to close. Preview progress stays in memory. Reopen **Campaign Overlay** from Start to return to setup while tracking. **Diagnostics** shows the overlay and route versions, tracking state, and the last event category in a shareable summary.
When you portal away from an unfinished task or pass a guide gate early, the HUD keeps a return destination for the active character. **Follow here** switches guidance to the current zone. Check an objective after completing it in game, and select its check again to correct it.
Open **Town Errands** from the town HUD banner or Settings. Confirm a hand-in after completing it in PoE 2. **Back to HUD** returns to the tracked route. For vendor searches, select an act or the linked build, enter a name and up to 50 characters of search text, and choose **Save search**. **Copy saved text** copies the selection for you to paste in game. **Defer** keeps the reminder available to restore on a later visit.
The app runs on Windows 10 22H2 or Windows 11 with x64 compatibility. Players can use campaign tracking and Smart Rolling’s starter catalog without Git, Rust, a terminal, or PoB2. Character Review and build guidance use PoB2 data.

## Updates and privacy

Close the overlay before updating and choose the same folder. Setup reads existing settings and progress beside the executable. Uninstall removes the application and its Start menu entries while leaving player saves in the install folder.

The overlay reads the English game log for zones, character identity when available, and recognized reward grants. It saves progress locally and has no telemetry or game account login. For profiles that backfill older rewards, a local cache stores the log position, character and zone context, and recognized reward IDs. The cache contains no chat or log copies. Optional build screen scans are requested manually and keep screen pixels in memory. Item Tools can read a copied item on request. Town Errands stores vendor searches and deferral choices locally by character and scope. Use synthetic logs, names, and build examples when filing issues. [Build Planner format](https://www.pathofexile.com/developer/docs)

## Windows signing

This release is unsigned. Windows may show **Unknown publisher** or a Microsoft Defender SmartScreen prompt. Download it from this repository’s release page and compare its SHA-256 with the checksum file.

This is an independent community project. Path of Exile 2 gameplay imagery belongs to Grinding Gear Games. The project is not affiliated with or endorsed by Grinding Gear Games. [GGG developer guidelines](https://www.pathofexile.com/developer/docs)

## Develop and contribute

[Contribution guide](CONTRIBUTING.md) · [MIT license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.md)

[The route format](docs/route-format.md) describes how the overlay assembles both editions from the JSON files in `routes/`. On Windows, run `cargo test --locked` with the pinned Rust toolchain. See the [Windows log performance checks](docs/client-log-performance.md) for the reproducible startup and log catch-up measurements. Maintainers can build the installer and portable ZIP locally with [the Windows packaging script](packaging/Build-Release.ps1).
