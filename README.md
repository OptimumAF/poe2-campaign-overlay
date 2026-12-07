# PoE 2 Campaign Overlay

**[Download for Windows x64](https://github.com/OptimumAF/poe2-campaign-overlay/releases/download/v0.1.0/PoE2-Campaign-Overlay-v0.1.0-Windows-x64-Setup.exe)** · [Releases, checksums, and portable ZIP](https://github.com/OptimumAF/poe2-campaign-overlay/releases/latest)

A local-first Windows companion for the Path of Exile 2 campaign. The bundled route covers Early Access 0.5.5 Acts 1–4. The permanent rewards checklist also covers the Early Access Interludes. Acts 5–6 and the 1.0 route are outside this release.

## Install and play

1. Run the Windows x64 installer and choose a writable folder, including a folder on your games drive. Setup installs for your Windows user. If you prefer the portable ZIP, extract it to a writable folder and run **Campaign Overlay.exe**.
2. Open **Campaign Overlay** from Start. Launch PoE 2 in windowed or borderless mode. The app checks for the log in Steam and registered Steam libraries, plus the standard standalone location. If it shows **Game log not found**, click **Find Client.txt** and choose `logs/Client.txt` in your game folder. **Waiting for PoE 2** means the log is readable.
3. Enter your character to start the campaign guide. Hover over an objective for its context. Use **[** and **]** to browse, the follow icon to resume zone tracking, and the lock icon to send task-row clicks through to the game. Open **Permanent Rewards** from the overlay settings or Start menu to review your character.

## Detours, quest choices, and tracking

- Hover over the overlay header and click **Pin** to save the current guide step. You can keep following or browse the detour. **Resume route** restores the pinned page immediately. If you pinned while following zones, following resumes when you re-enter the saved area.
- Connect a build in **Build Guidance**, then open **Quest Choices** to save a reward and an optional reason. The overlay shows the reminder when the log reports the relevant area. Each imported build snapshot has its own choices. [Campaign reward reference for the bundled route](https://questing.wiki/path-of-exile-2/guides/campaign-permanent-rewards/)
- Open **Settings** from the waiting window or use the overlay gear. **Tracking status** shows the watched log, the last zone read, and the active Permanent Rewards checklist. **Preview overlay** opens a desktop preview to check placement and try **[** and **]** without opening PoE 2.

The app runs on Windows 10 22H2 or Windows 11 with x64 compatibility. It needs no Git, Rust, terminal, PoB build, or beta features for campaign tracking.

## Updates and player data

Close the overlay before updating and choose the same folder. Existing saves beside the executable are used in place. Setup preserves `progress.json`, `rewards.json`, `overlay-settings.json`, `build-link.json`, `quest-choices.json`, and `log-settings.json`. Uninstall using Windows Settings to remove the application and its Start menu entries. Player files stay in the installation folder so you can reinstall or back them up.

The overlay reads the English game log for zones, character identity when available, and recognized reward grants. The app saves progress locally and has no telemetry or game account login. Never attach your live log, save files, or build exports to an issue. The optional Build Guidance beta takes a screenshot on a manual scan request and checks locally available PoB2 data. Screen pixels stay in memory for the scan. The separate **Add to Build Planner** action writes a local build file through the game's documented format. [Build Planner format](https://www.pathofexile.com/developer/docs)

## Windows signing

This release is unsigned. Windows may show **Unknown publisher** or a Microsoft Defender SmartScreen prompt. Download it from this repository's release page and compare the SHA-256 with its checksum file. Review any Windows message before deciding whether to run the file.

This is an independent community project. It is not affiliated with or endorsed by Grinding Gear Games. [Grinding Gear Games developer guidelines](https://www.pathofexile.com/developer/docs)

## Develop and contribute

See the [contribution guide](CONTRIBUTING.md), [MIT license](LICENSE), and [third-party notices](THIRD-PARTY-NOTICES.md). The bundled route lives in `routes/poe2-early-access.json`. Use synthetic logs, names, and build examples. On Windows, the pinned Rust toolchain can run `cargo test --locked`. The read-only Actions workflows check code and can produce installable release candidates for maintainer review.
