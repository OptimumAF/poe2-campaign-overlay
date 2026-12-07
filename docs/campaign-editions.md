# Campaign Edition and progress

Open **Settings → Campaign Edition** from the overlay. The waiting window and the Permanent Rewards shortcut also provide access. Choose your game edition, character, and starting point. The game log can identify some characters and zones, while the edition, league, and prior story state are player choices.

Select **Preview selection** to see the destination, the route checkmarks eligible for copying, and any recorded Interlude rewards for the named character. Select **Save for next launch**, then close Settings and restart the overlay to switch. If progress changes after the preview, review the selection again.

| Start | Overlay behavior |
| --- | --- |
| New character | Use the Riverbank page. Enter a named league profile to keep a fresh league separate. |
| Returning from Early Access Acts 1–4 | Use the character's last matching checkpoint and copy matching guide checkmarks. Browse to the correct page or enter a known area when the checkpoint is unavailable. |
| Returning from the Interludes | Show the Kingsmarch handoff. Use the in-game quest to continue. |
| Established Atlas character | Pause campaign steps and show Atlas as the selected destination. |
| Start the new story | Switch an established character to the Kingsmarch handoff. |
| Continue saved route | Reopen the selected profile with its existing progress. |

Use a blank league profile to import a named character from the original Early Access save into Full Release. The default Early Access profile still uses its original progress and rewards files. A named league starts with separate local files even when a character name matches a prior league. You can return to an older profile through the same selector. [GGG full-release FAQ](https://store.steampowered.com/news/app/2694490/view/698783137904199598)

Migration copies matching guide checkmarks and resume entries once. Manual reward checkmarks and historical reward receipts remain in Early Access. Full Release shows the provisional Acts 1–4 checklist. It excludes the old Interlude sections. New profiles use new log lines for automatic tracking, so enter a supported zone after switching to get a fresh position. The overlay cannot move characters or change any game progress.

The local selection is stored in `campaign-edition.json`. Additional profiles keep their own `progress.<edition>.<league>.json` and `rewards.<edition>.<league>.json` beside the overlay. Existing visual settings, build links, and the selected log path are shared. The provisional 1.0 guide reuses the reviewed Early Access Acts 1–4 pages. The Act 5 entrance, Acts 5–6 guide, and release-specific rewards still need live validation. See the [campaign coverage notes](campaign-coverage.md).
