# Native UI guide

The campaign HUD is for quick reading during play. Put the destination and next action before details, use explicit labels for optional rewards and notices, and keep longer evidence in Settings. Keep passive feedback nonactivating. HUD controls belong in the header and the locked objective body passes clicks through. Use text as well as color for a match, warning, completion, or selection.

Settings and tools share the dark canvas, grouped navigation, owner-drawn buttons, and bottom status area in [rewards_window.rs](../src/rewards_window.rs). Build controls with its `control` helper. Leave room for a distinct keyboard focus outline and keep the logical tab order aligned with reading order. Use [native_layout.rs](../src/native_layout.rs) for DPI, work-area fitting, and accessible names for fields whose labels are drawn by the parent. Keep context and recovery instructions visible even when a control is disabled.

## Settings example · Overlay & Tracking

- **Entry and task** · Choose Overlay & Tracking in Settings or launch Overlay Settings from Start. The page separates appearance from the current log and checklist.
- **Immediate changes** · Changing the background, opacity or compact mode updates the sample on the page and applies to the HUD. The status explains that these changes save automatically. Disable the opacity slider unless Dimmed is selected.
- **Recovery** · Reset HUD position restores top-center placement. Preview overlay opens a safe preview. Missing-log setup offers the Client.txt picker. A save error appears beside the settings.
- **While tracking** · Resume following returns manual browsing to the last detected zone. Pass clicks through objectives controls the read-only HUD body. Both reflect the running HUD's state.
- **Implementation** · `Dialog::apply_appearance`, `Dialog::update_tracking` and `Preferences::update` own these interactions. Change one persisted preference at a time so a HUD action and a Settings action can retain one another’s values.

## Setup example · Tracking readiness

Open Campaign Overlay from Start. The window separates a missing or unreadable log, a closed or minimized game, an old log, a pending zone event, a zone outside the guide, and a hidden HUD. A supported zone in a visible game shows the HUD. The Start shortcut reopens setup while it is running. The log chooser offers detected installations and opens the Windows picker for an alternate path. Manual guide uses the preview renderer with disposable progress. Diagnostics uses only version fields and fixed state and event labels.

Use a disposable Windows directory and synthetic log to exercise missing, restored, and rotated paths. Try the manual guide and confirm it can be dismissed without writing campaign progress. Open diagnostics and compare its contents with a fixture that includes a synthetic name and path. Check layout and tab order at 96, 144, and 192 DPI. [log_setup.rs](../src/log_setup.rs)
## Campaign example · Town Errands

Open the page from Settings or the town HUD banner. Show the live town and character above ready hand-ins, with required story actions first. Confirm an explicit selection and remove it after the guide accepts the check. Keep the next destination visible beside the hand-in list. For an offline visit, let the player choose a saved character in Permanent Rewards and prepare vendor searches by act. A linked build for the character adds a build scope. Show deferred searches in the list with an explicit restore action, and copy the saved text on request. [town_controls.rs](../src/town_controls.rs)
## Tool example · Waystone Check

- **Input** · Paste a copied Waystone or hand it off from Inspect Item. Show which rules profile is active and keep tablets distinct from the Waystone.
- **Result** · Show the item, verdict, modifier text and any relevant threshold together. The player can pin a concise result with the source item named.
- **Empty** · State how to copy an item in PoE 2 and which button accepts it.
- **Stale or invalid** · An edited rule clears the prior result and disables pinning and copying the previous search. Point to Check. Explain parse errors in the result panel and keep the draft available for correction.
- **Implementation** · [waystone_controls.rs](../src/waystone_controls.rs) owns input and display state. [waystone_check.rs](../src/waystone_check.rs) evaluates the rules. The shared footer in `Dialog::refresh_status` carries the character and league without occupying the tool's input area.

## Test with disposable inputs

- **Compare Gear** · Keep the selected scope and both input names above the result. Put applicability warnings and numerical evidence first. Keep secondary fields below the result. Verify tab order, a populated swap, and an invalid paste that preserves the previous item.
- **Character Review and Campaign Edition** · Keep the active character or profile visible while a draft is edited. Keep stale-save or pending-profile details beside the affected recommendation or selection. Exercise an invalid PoB2 save followed by a readable save, and an edited campaign preview followed by a new preview and staged save.
- **Smart Rolling** · Enter a draft Advanced regex and choose **Preview Check banner** with an Attack Speed match and then a miss. Confirm the result in Settings, unchanged focus, and automatic dismissal. [craft_window.rs](../src/craft_window.rs) shares the renderer with the live banner and keeps the preview separate from the Check and Roll handlers.
- **Build Guidance** · Link a synthetic build and use **Save copy…** to exercise export to a scratch folder. Reopen the file as a build and try exporting to the same filename to verify the original survives. Use **Add to Build Planner** for the in-game handoff path. [build.rs](../src/build.rs) validates the export and [storage.rs](../src/storage.rs) publishes it without overwriting an existing plan.

Use the [UI acceptance checklist](ui-acceptance.md) when adding or changing a surface.
