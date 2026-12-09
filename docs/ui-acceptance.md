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

- [ ] **Input.** With the HUD locked over PoE 2, a harmless left click, right click and wheel step on the header, title, a notice row, an objective, the transparent padding and the pinned result each reach the game. A drag that starts inside the HUD and ends outside reaches the game, and so does the reverse. PoE 2 keeps focus throughout.
- [ ] **Hover.** Moving the pointer across the locked HUD shows no toolbar, explanation, highlight or text shift.
- [ ] **Recovery.** **Overlay Settings → Lock HUD** unlocks a running HUD. After a restart the HUD comes back locked and can be unlocked the same way. **Reset HUD position** recovers an off-screen HUD.
- [ ] **Priority.** With a resume notice, detour, reward review, timer, quest reminder and pinned result shown together in compact mode, the next objective stays visible and readable.
- [ ] **Updates.** Repeated identical log lines do not redraw or move the HUD. Transient rows expire on their own timer.

`locking_makes_the_whole_live_hud_ignore_the_pointer` and `overlay_renders_every_page_with_compact_rows_and_hover_only_controls` cover the window styles, hover suppression, locked click no-ops and stacked compact height. They cannot prove that Windows routes input to PoE 2. Record the first checklist item from a live session, or mark it **unverified**.

On Windows, run `cargo test --locked`. The existing settings window test opens the real controls with synthetic data, reopens persisted settings, and sends DPI-change messages to exercise native control bounds and tab reachability. The HUD test paints the bundled route in both modes and checks real layered-window styles. Use the application’s **Preview overlay** for repeatable human inspection, and still check live focus and foreground clicks separately.
