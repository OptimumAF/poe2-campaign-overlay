# Smart Rolling

Open **Settings → Smart Rolling → Build regex**. Search the catalog, add entries, and select **Match all** when the item needs every chosen condition. Multiple unique names are alternatives. Select a numeric mod in the selected list to set a minimum. Preview the built-in sample or copy an item in the English PoE 2 client and choose **Preview clipboard**. The preview shows the lines that matched.

The embedded starter catalog is available offline without PoB2. It covers common modifiers and properties and is labeled with its source and coverage. To check an unlisted item, choose **Unique name**, **Base type**, **Mod line**, **Item property**, or **Tooltip line**, enter its exact text, and choose **Add exact line**. These manual entries are part of the saved target.

**Copy game search** copies the compatible pattern for you to paste into the stash or vendor search box. Choose **Stash search (250)** for the tested Windows stash field or **Compatibility (50)** for vendors and older clients. The budget includes quotes and spaces. If a search is too long or cannot preserve a rule such as a fractional minimum roll or exact unique identity, the builder shows the reason and keeps the selection available for the overlay. The overlay patterns have a separate 2,048-byte budget.

Use **Advanced regex** for hand-written patterns over the full English item copy. It highlights the first nonempty match. Use `(?i)` for case-insensitive matching, `|` for alternatives, and `(?m)` for line anchors. [Rust regex syntax](https://docs.rs/regex/latest/regex/#syntax)

Choose **Preview Check banner** to see the current draft target’s match or miss in the gameplay-style banner. It uses the last previewed item or the built-in sample. The verdict stays in Settings after the banner closes in five seconds. Preview never arms Roll or asks the game to copy an item. It follows the current confetti and Windows animation settings.

Name the target and choose **Save target**. Check **Enable in-game hotkeys** before saving if you want to use the shortcuts while PoE 2 is focused.

| Control | What it does |
| --- | --- |
| Ctrl+Shift+L | While hovering the item, requests the game's ordinary Ctrl+C item copy once. The overlay checks the new matching clipboard event and shows a match or miss. |
| Ctrl+Shift+K | After a completed Check in the same modifier hold, sends one click at the cursor. Select the currency in the game yourself first. Check again before another Roll. |
| Physical mouse click | Goes directly to the game. |

Hold Ctrl and Shift through Check and Roll. Releasing either key dismisses the result and clears readiness. Changing focus or the saved tool settings also clears readiness. A Check already waiting for its copy stays in flight. Early Roll presses are discarded. Each verified item copy can permit one Roll, including a match. **Target matched** shows the matching item text in amber, and **No match** shows in plain text. The bottom line shows whether Roll is available. **Roll ready** appears only after a fresh verified Check. On a match, it warns that Ctrl+Shift+K would reroll the matched item. After a roll, the banner changes to **Rolled · not checked yet** and shows the previous result as **Before this roll**. **Roll used** stays until you check the new item with Ctrl+Shift+L. A clipboard change, focus change or failed check shows **Roll unavailable** or dismisses the banner. Confetti follows Windows’ animation setting and can also be turned off in Smart Rolling.

The overlay only reads item text for a deliberate Check. It checks the Windows clipboard sequence, the copy's timing, and which process owns the clipboard. An update from an earlier hold can be discarded without reading its contents. If an abandoned copy is still outstanding, use the game's ordinary Ctrl+C on an item and then start with a new Check. A clipboard with unverified origin or unexpected item text cannot enable Roll. The copied item stays on the clipboard. The overlay saves only the target and options in `craft-check.json`.

The overlay sends one requested copy for a Check and one click for an eligible Roll. It does not select currency, move the pointer, or repeat rolls. Grinding Gear Games publishes rules for manual invocations and clipboard reads, and those rules do not specifically address using a completed inspection to permit a subsequent shortcut. This independent feature has no GGG endorsement. [Developer rules](https://www.pathofexile.com/developer/docs) · [Terms of Use](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy)
