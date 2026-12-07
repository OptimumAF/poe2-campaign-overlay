# Craft Check

Open **Settings → Craft Check**. Name the target, enter a regular expression, and use **Preview sample** to see what it matches on a synthetic bow. Check **Enable in-game hotkeys** and save to use it while Path of Exile 2 is focused.

Craft Check searches the entire English item copy, including its header, properties, and modifiers. It highlights the first nonempty match. Patterns are case-sensitive by default. Use `(?i)` for case-insensitive matching, `|` for alternatives, and `(?m)` to make `^` and `$` apply to individual lines. The Rust regex engine supports Unicode and does not provide look-around or backreferences. [Rust regex syntax](https://docs.rs/regex/latest/regex/#syntax)

| Control | What it does |
| --- | --- |
| Ctrl+Shift+L | While hovering the item, requests the game's ordinary Ctrl+C item copy once. The overlay checks the new matching clipboard event and shows a match or miss. |
| Ctrl+Shift+K | After a completed Check in the same modifier hold, sends one click at the cursor. Select the currency in the game yourself first. Check again before another Roll. |
| Physical mouse click | Goes directly to the game. Craft Check does not handle mouse clicks. |

Hold Ctrl and Shift through Check and Roll. Releasing either key, changing focus, or changing the saved tool settings clears readiness. A Check already waiting for its copy stays in flight. Early Roll presses are discarded. Each verified item copy can permit one Roll, including a match. **Congrats** and the highlighted text help you decide when to stop. You can leave confetti off, and the overlay also respects the Windows reduced-motion setting.

The overlay only reads item text for a deliberate Check. It checks the Windows clipboard sequence, the copy's timing, and which process owns the clipboard. An update from an earlier hold can be discarded without reading its contents. If an abandoned copy is still outstanding, use the game's ordinary Ctrl+C on an item and then start with a new Check. A clipboard with unverified origin or unexpected item text cannot enable Roll. The copied item stays on the clipboard. The overlay saves only the target and options in `craft-check.json`.

The overlay sends one requested copy for a Check and one click for an eligible Roll. It does not select currency, move the pointer, or repeat rolls. Grinding Gear Games publishes rules for manual invocations and clipboard reads, and those rules do not specifically address using a completed inspection to permit a subsequent shortcut. This independent feature has no GGG endorsement. [Developer rules](https://www.pathofexile.com/developer/docs) · [Terms of Use](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy)
