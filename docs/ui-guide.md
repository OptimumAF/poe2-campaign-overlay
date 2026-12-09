# Native UI guide

The campaign HUD is for quick reading during play. Put the destination and next action before details, use explicit labels for optional rewards and notices, and keep longer evidence in Settings. Keep passive feedback nonactivating. HUD controls belong in the header and appear on hover only while unlocked. Use text as well as color for a match, warning, completion, or selection.

## Locked HUD contract

A locked HUD belongs to the game. [windows.rs](../src/windows.rs) enforces this in three places. Keep all three when you add a HUD feature.

| Concern | Rule | Code |
| --- | --- | --- |
| Input | Every HUD window is `WS_EX_LAYERED \| WS_EX_TRANSPARENT \| WS_EX_NOACTIVATE` while locked. That covers the header and notices, the objectives, and the pinned result. Clicks, wheel and drags reach PoE 2. | `header_style`, `task_style`, `set_objectives_locked`; header `WM_NCHITTEST` returns `HTTRANSPARENT` when `passes_input()` |
| Hover | Hover is polled with `GetCursorPos`, so transparency alone does not silence it. Locked hover yields no toolbar, explanation, highlight or layout change. | `hover_position` filters every hover consumer: `poll_window` and `update_hover` |
| Clicks | `click_header`, `click_task` and `defer_task` return early while locked. Only the desktop preview can reach a locked header, and there only its lock glyph responds. | `click_header` |

A locked HUD shows a static lock glyph in place of the hover toolbar. Locking from the header shows a 10-second notice with the unlock path (`LOCK_NOTICE`). Paging with `[` and `]` uses raw input and keeps working while PoE 2 has focus. The player unlocks from **Overlay Settings → Lock HUD**, reached from the Start shortcut or by reopening Campaign Overlay and choosing **Settings**. The lock persists in campaign progress.

**Adding a HUD feature.** Choose its rank, lifetime and retrieval before drawing it.

1. *Rank.* `Overlay::draw` lays the HUD out top to bottom, and that order is the priority. Header (act, page, title) → resume, reward review, detour or return, spoiler, landmark, town, boss prep and ascendancy rows → travel line → objectives (compact: the next objective only) → next or destination line (compact only, and omitted when the next objective already names that zone) → cleanup, landmark and boss detail → timer → quest reminders → beta screen hint → unlocked hover explanation → pace → one muted notice line (lock notice, preview help or coverage) → pinned tool result. In locked compact mode the current objective or travel instruction follows the title. Informational notices move below it, and their click controls are hidden. A return destination or pinned reward cleanup stop stays first when it is the current action. Give a new row priority only if it changes the player's next decision. Otherwise put it below the objectives or in Settings.
2. *Lifetime.* Passive rows must not change unless the underlying state changes. Give transient rows a timer in `poll_window`, as `RESUME_TIME` and `LOCK_NOTICE_TIME` do, and clear them when the page or character changes. A locked player cannot click to dismiss, so a timer is the dismissal path.
3. *Retrieval.* A locked row cannot be clicked, so every detail it hides must be reachable from Settings or the owning tool. Name that place in the row or in its Settings page.
4. *Tests.* Extend `overlay_renders_every_page_with_compact_rows_and_hover_only_controls` with the row's height in full and compact modes. Assert that a locked `click_header` on it changes nothing.

Settings and tools share the dark canvas, grouped navigation, owner-drawn buttons, and bottom status area in [rewards_window.rs](../src/rewards_window.rs). Build controls with its `control` helper. Leave room for a distinct keyboard focus outline and keep the logical tab order aligned with reading order. Use [native_layout.rs](../src/native_layout.rs) for DPI, work-area fitting, and accessible names for fields whose labels are drawn by the parent. Keep context and recovery instructions visible even when a control is disabled.

## Settings example · Overlay & Tracking

- **Entry and task** · Choose Overlay & Tracking in Settings or launch Overlay Settings from Start. The page separates appearance from the current log and checklist.
- **Immediate changes** · Changing the background, opacity or compact mode updates the sample on the page and applies to the HUD. The status explains that these changes save automatically. Disable the opacity slider unless Dimmed is selected.
- **Placement** · The HUD position is saved as a player-chosen anchor (`position_anchor`) plus a drag offset. **Reset HUD position** restores the top-center default, and **Lower HUD position** moves it below game headings. **Top-left HUD position** sets the anchor to the top-left corner so it clears the centered boss and monster bars. In a game window too narrow to fit beside those bars, the HUD starts below them at the left edge instead (`hud_anchor`). The placement depends only on the game window size and never moves during play. Older settings without an anchor keep their top-center offsets.
- **Recovery** · Reset HUD position restores top-center placement. Preview overlay opens a safe preview. Missing-log setup offers the Client.txt picker. A save error appears beside the settings.
- **While tracking** · Resume following returns manual browsing to the last detected zone. **Lock HUD · clicks reach PoE 2** makes the whole HUD ignore the mouse, and the line above the tracking panel explains that it unlocks here. Both controls reflect the running HUD's state and stay disabled while no HUD is running.
- **Implementation** · `Dialog::apply_appearance`, `Dialog::update_tracking` and `Preferences::update` own these interactions. Change one persisted preference at a time so a HUD action and a Settings action can retain one another’s values.

## Settings example · Quest Choices

The linked build and selected quest define the reminder. Show the saved reward and reason on entry. Retain a draft while the player visits another quest or Settings page, keyed to the build and quest. Enable **Save reminder** after an edit and confirm when it saves. Choosing **No reminder** and saving clears the stored choice. If there is no linked build, show **Open Build Guidance** where the player can recover.

## Setup example · Tracking readiness

Open Campaign Overlay from Start. The window separates a missing or unreadable log, a closed or minimized game, an old log, a pending zone event, a zone outside the guide, and a hidden HUD. A supported zone in a visible game shows the HUD. **Hide status** dismisses setup and keeps tracking in the background. Closing the status window outside the guide also keeps tracking. Use the Start shortcut to reopen the panel. A supported zone shows the HUD again, and a new log error reopens setup. The log chooser offers detected installations and opens the Windows picker for an alternate path. Manual guide uses the preview renderer with disposable progress. Diagnostics uses only version fields and fixed state and event labels.

Use a disposable Windows directory and synthetic log to exercise missing, restored, and rotated paths. Try the manual guide and confirm it can be dismissed without writing campaign progress. Open diagnostics and compare its contents with a fixture that includes a synthetic name and path. Check layout and tab order at 96, 144, and 192 DPI. [log_setup.rs](../src/log_setup.rs)
## Campaign example · Town Errands

Open the page from Settings or the town HUD banner. Show the live town and character above ready hand-ins, with required story actions first. Confirm an explicit selection and remove it after the guide accepts the check. Keep the next destination visible beside the hand-in list. For an offline visit, let the player choose a saved character in Permanent Rewards and prepare vendor searches by act. A linked build for the character adds a build scope. Show deferred searches in the list with an explicit restore action, and copy the saved text on request. [town_controls.rs](../src/town_controls.rs)
## Tool example · Waystone Check

- **Input** · Paste a copied Waystone or hand it off from Inspect Item. Show which rules profile is active and keep tablets distinct from the Waystone.
- **Result** · Put the verdict and the highest-priority matched rules first. Show each matched modifier beside its roll and threshold, then list the Waystone and numbered Tablets. The player can pin a concise result with the source item named.
- **Empty** · State how to copy an item in PoE 2 and which button accepts it.
- **Stale or invalid** · An edited rule clears the prior result and disables pinning and copying the previous search. Point to Check. Explain parse errors beside the draft and retain the entered items after an invalid paste.
- **Implementation** · [waystone_controls.rs](../src/waystone_controls.rs) owns input and display state. [waystone_check.rs](../src/waystone_check.rs) evaluates the rules. The shared footer in `Dialog::refresh_status` carries the character and league without occupying the tool's input area.

## Test with disposable inputs

- **Trade Search** · An edited bound stays with its stat and roll as the player moves through the editor. An invalid bound keeps the previous selection and focuses the editor. **Save brief** persists the draft. Test two stats, one with two rolls, and verify both corrected limits after switching away and back.
- **Compare Gear** · Keep the selected scope and both input names above the result. Put applicability warnings and numerical evidence first. Keep secondary fields below the result. Verify tab order, a populated swap, and an invalid paste that preserves the previous item.
- **Character Review and Campaign Edition** · Keep the active character or profile visible while a draft is edited. Keep stale-save or pending-profile details beside the affected recommendation or selection. Exercise an invalid PoB2 save followed by a readable save, and an edited campaign preview followed by a new preview and staged save.
- **Smart Rolling** · Enter a draft Advanced regex and choose **Preview Check banner** with an Attack Speed match and then a miss. Confirm the result in Settings, unchanged focus, and automatic dismissal. [craft_window.rs](../src/craft_window.rs) shares the renderer with the live banner and keeps the preview separate from the Check and Roll handlers.
- **Build Guidance** · Show the linked build beside the input and identify replacements that are still drafts. Disable export until the player connects or clears a replacement. Use **Save copy…** to export a synthetic build to a scratch folder. Reopen the file as a build and try exporting to the same filename to verify the original survives. Use **Add to Build Planner** for the in-game handoff path. [build.rs](../src/build.rs) validates the export and [storage.rs](../src/storage.rs) publishes it without overwriting an existing plan.

Use the [UI acceptance checklist](ui-acceptance.md) when adding or changing a surface.
