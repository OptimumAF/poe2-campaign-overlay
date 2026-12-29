# UI acceptance

For each affected surface, record the entry point, player task, input and result, outcomes for applicable states, and the revision tested. Include a capture at native size with a synthetic profile. For every issue observed, record how the player recovers.

| Dimension | Weight | Check |
| --- | --- | --- |
| Task clarity and completion | 25% | Find the action and finish the primary task from its usual entry. |
| Readability and hierarchy | 20% | Read the action, result, and active context at the supported size. |
| Interaction and feedback | 20% | Follow focus, know when changes take effect, and recover from mistakes. |
| Accessibility and display resilience | 20% | Use keyboard controls and visible focus. Check long text, contrast, resizing or display changes, and reduced motion where relevant. |
| Consistency and visual finish | 15% | Follow the shared control, layout, and state patterns. |

Score each dimension from 0 to 10 and multiply by its weight. A screen clears the gate at 9.0 only after verifying all applicable dimensions. A broken primary task, loss of settings, unreadable critical text, focus theft during a passive action, or an unreachable essential action fails the screen. Mark a missing native check as unverified. Surface scores are individual.

- Launch the affected surface through the HUD, readiness window, Start menu, hotkey, or owning tool as appropriate.
- Walk the primary task, then its relevant empty, partial, invalid, stale, and error states. For cross-tool handoffs, verify input and character/build identity at both ends.
- Use Tab, Shift+Tab, the arrow keys, Enter and Escape where applicable. Verify the focused control is identifiable and the correct dismiss or save path runs.
- Inspect a normal Windows display and a high-DPI display. Check the smallest supported work area and wrap a long value. Move the window across displays when one is available.
- For a passive HUD action, verify game focus, click-through and placement with PoE 2 open. Cover bright and dark terrain and crowded scenes. For Craft Check, verify the match, miss, expired and reduced-motion states without spending currency.
- Identify native game observations, native fixture observations, and automated checks separately. Use synthetic input for screenshots and report any unverified condition.

## Locked HUD gate

Any change to [windows.rs](../src/windows.rs), the pinned result, or a HUD notice must keep the [locked HUD contract](ui-guide.md#locked-hud-contract). Each item below is an automatic failure if it breaks.

- [ ] **Input.** With the HUD locked over PoE 2, a harmless left click, right click and wheel step on the header, title, a notice row, an objective, the transparent padding and the pinned result each reach the game. So does a click one pixel outside each side of the padlock. A drag that starts inside the HUD and ends outside reaches the game, and so does the reverse. A game drag that crosses the padlock continues. PoE 2 keeps focus throughout.
- [ ] **Padlock.** One left click on the locked padlock unlocks the HUD. The game control underneath it does not activate, and PoE 2 keeps focus. One click on the same glyph on the unlocked header locks it again, without bouncing back. Verify compact and expanded modes, at least one transparent backdrop, and each display scale available. In the desktop **Preview overlay**, only the padlock responds while it is locked. The header cannot be dragged, and Escape still closes a focused preview.
- [ ] **Hover.** Moving the pointer across the locked HUD, including the padlock, shows no toolbar, explanation, highlight, cursor change or text shift.
- [ ] **Recovery.** The padlock and **Overlay & Tracking → Lock HUD · padlock only** each unlock a running HUD. The checkbox remains the keyboard path. After a restart the HUD comes back locked and can be unlocked either way. **Reset HUD position** recovers an off-screen HUD.
- [ ] **Priority.** With a resume notice, detour, reward review, timer, quest reminder and pinned result shown together in compact mode, the next objective stays visible and readable.
- [ ] **Updates.** Repeated identical log lines do not redraw or move the HUD. Transient rows expire on their own timer.

`locking_makes_the_whole_live_hud_ignore_the_pointer` and `overlay_renders_every_page_with_compact_rows_and_hover_only_controls` cover the window styles, hover suppression, locked click no-ops and stacked compact height. They call `click_header` directly. They passed while Windows could not deliver a click to the live padlock, so they do not prove routing.

`locked_padlock_is_the_only_click_target` builds HUD windows through the production `create_hud_windows`. It shows them, without activating them, over a fixture game on another thread. Both threads run on a private Win32 desktop that is never switched to. Nothing appears on the user's screen, and a running PoE 2 or any other topmost window cannot cover the fixture. The desktop closes after its windows and threads are gone. The fixture is not topmost. The live test HUD is topmost and the preview sits at the top of ordinary windows, as in production. It asks Windows which window owns each point with `WindowFromPoint`, the same hit test used for mouse routing. The padlock must own its center, all four inside edges and two corners. The game must own the points one pixel outside each side, the header padding, act label, title, objective text and padding, the notice area and the pinned result. It covers live expanded dimmed, live compact transparent and live compact solid modes. It also covers preview expanded dimmed and preview compact transparent modes, each in the HUD's DPI context and per-monitor DPI. It then sends the padlock's own messages through the real window procedures. These check activation, cursor, hover, stray releases, drag-off, right-click, one-click unlock, relocking from the header, and the boundary after relocking. For the preview it also checks that Escape closes it. It sends no pointer input.

`padlock_takes_a_real_click_and_the_game_keeps_the_rest` is ignored by default because it moves the real pointer and sends left clicks to fixture windows. On an idle Windows desktop, switch from the game to a neutral foreground window and move the pointer to an unobstructed monitor before starting. Run it alone with `cargo test --locked padlock_takes_a_real_click -- --ignored --test-threads=1`. In live compact, live expanded and preview compact modes, it sends real clicks to the title and just right of the padlock. It then unlocks with the padlock and relocks from the header, and drags from the title across the padlock under game capture. Before every press, it checks that the cursor arrived and that Windows routes that point to the intended fixture window. It checks the whole drag path before pressing. If another window covers the fixture, it stops with an error before sending any button, and it restores the pointer on exit. None of these tests involve PoE 2. Record the first two checklist items from a live session, or mark them **unverified**.

**Padlock pass at 1a81123c207f.** The private-desktop routing regression and guarded Windows pointer fixture passed. At physical 96 DPI, a separate-process release fixture passed top-center, top-left, restart recovery, both preview modes and the native Settings unlock. PoE 2 kept focus during left- and right-clicks through the stash header. A paired window-message test unlocked the live HUD without selecting the tab below it. An ordinary live click on the padlock, a game drag across the icon with a notice and pin, and physical high-DPI input remain open. The 1920 × 1080 boss-bar replay is footprint evidence only. See [the Windows UI review](ui-review.md#locked-hud-padlock-and-click-through--1a81123c207f) for the evidence and remaining checks.


On Windows, run `cargo test --locked`. The existing settings window test opens the real controls with synthetic data, reopens persisted settings, and sends DPI-change messages to exercise native control bounds and tab reachability. The HUD test paints the bundled route in both modes and checks real layered-window styles. Use the application’s **Preview overlay** for repeatable human inspection, and still check live focus and foreground clicks separately.

## Latest locked HUD and Windows tool evidence

Implementation tested at `3a0548efd54c22483c5658e2d541db389067747f` with the original live input pass at `14ba3ca`. See the [player-controlled review](ui-review.md#player-controlled-locked-hud-and-live-windows-tools) for frame names, scores and entry points.

- **Live input and hover.** Passive Skills closed after a click through task padding. A wheel step over an objective zoomed the game. Drags across an objective edge and into pinned text panned the tree. The HUD did not reveal controls or move in those observations. Right-click feedback and input through all of the notice and text regions remain open.
- **Recovery and placement.** The live HUD responded to **Overlay & Tracking → Lock HUD** and could be relocked. Keyboard activation of **Lower HUD position** cleared the Passive Skills heading. Position persisted across a test process restart. The Windows suite measures Reset and Lower positions and focus progression at simulated 96, 144 and 192 DPI.
- **Footprint.** The 96-DPI, 2560 × 1440 Riverbank comparison included a hidden frame and locked compact and expanded frames with a timer and pin. A separate live frame included a lock notice. Bright terrain, a dark interior, a busy fight, and the complete notice stack remain open.
- **Craft Check.** Native preview verified the match, miss and automatic dismissal, with banner focus left in Settings. Windows fixtures exercise invalid input, one Roll per completed check, loss of readiness on expiry, click packet boundaries and the reduced-motion decision. The physical Check hotkey and the live mouse path remain open.
- **Build tools.** A Windows Character Review fixture picked up a revised matching XML on its own. The existing live Planner route is supported by the previous matching-class game check. The beta screen reader recognized the live Passive Skills panel and the zero-point fallback fit after wrapping was fixed. The node box during zoom and pan and the automatic refresh after a fresh live PoB2 import remain open.

## Claude Opus 5.5 follow-up

Implementation tested at `0d2549987fec733c6cb7a816c2236a8e99bdcf6b`. See the [Windows UI review](ui-review.md#claude-opus-55-playability-pass) for the test method and capture names.

- **Live HUD.** A click through objective lettering focused the game’s passive search field. Wheel over the notice and a drag from the pin changed the live tree, with PoE 2 foreground throughout the 127-sample drag observation. Verify remaining right-click steps and complete the bright and dark scene checks before marking the full gate.
- **Placement.** The opt-in top-left position moved the live HUD clear of the Rust King’s centered health bar at 2560 × 1440. Native Settings verified Top-left, Lower and Reset. Narrow-window positions and DPI layout checks used fixtures. A true hidden frame requires verifying that the app is absent from the captured pixels as well as the reported window list.
- **Craft Check.** The real Windows preview showed a match and a miss and expired without activation. The native banner renderer and a disposable Roll state fixture verified current, used and stale text without game input. Physical Check and ordinary click feedback with the live banner are still open.
- **Trade.** The Windows Trade fixture kept the last valid bounds during invalid edits and preserved both minima across roll switches and save. The release render shows both 13 and 27 in Wanted stats and the complete selected Lightning Damage name beside them. The detailed brief and reports still include the advanced-copy tier ranges.

## Six-act campaign checks

- Use a clean folder with a synthetic Client.txt. Open Settings → Campaign Guide. Check 98 zones, Act 5 (18), Act 6 (9), a quest search, zero results, Clear, and a report. Switch to spoiler-light mode and verify the masked list. Browsing must keep the tracked zone.
- On an old unscoped save, use Campaign Edition → Full Release 1.0 → Continue saved route → Preview selection → Save for next launch. Restart in the fixture. Check the Kingsmarch crossing, a return after the Grand Arena, three dream rescues in varied order, the Nexus and the Refuge. Compare hashes of legacy files. Test discard with a second selection.
- Check the next action above resume and reward notes in expanded and compact HUDs. Mark the first objective and check the next visible row. Verify that a locked HUD routes only padlock clicks to the overlay.
- Select a fixture character in Permanent Rewards. Verify four Act 5 and two Act 6 rewards, a manual claim, a restart and a second character. A visit alone must leave the claim open. A legacy profile must still show Interludes.
- Record synthetic log checks separately from a real transition. For a live replay, verify the actual zone IDs and NPC choices without posting character names or raw logs.
