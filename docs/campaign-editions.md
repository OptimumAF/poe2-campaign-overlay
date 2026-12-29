# Campaign Edition and progress

Open **Settings → Campaign Edition** from the overlay. The waiting window and the Permanent Rewards shortcut also provide access. Choose your game edition, character, and starting point. The game log can identify some characters and zones, while the edition, league, and prior story state are player choices.

New installs start on **Full Release 1.0**. An existing edition or a legacy Early Access save keeps its current guide. To browse all six acts without importing a character, choose **Continue saved route** and leave the character and league blank.

Select **Preview selection** to see the destination, the route checkmarks eligible for copying, and any recorded Interlude rewards for the named character. Select **Save for next launch**, then close Settings and restart the overlay to switch. If progress changes after the preview, review the selection again.

| Start | Overlay behavior |
| --- | --- |
| New character | Use the Riverbank page. Enter a named league profile to keep a fresh league separate. |
| Returning from Early Access Acts 1–4 | Use the character's last matching checkpoint and copy matching guide checkmarks. Browse to the correct page or enter a known area when the checkpoint is unavailable. |
| Returning from the Interludes | Take the ship from Kingsmarch to Oriath Harbour. Tracking continues in Act 5. |
| Established Atlas character | Pause campaign steps and show Atlas as the selected destination. |
| Start the new story | Switch an established character to the Kingsmarch handoff. |
| Continue saved route | Reopen the selected profile with its existing progress. |

Use a blank league profile to import a named character from the original Early Access save into Full Release. The default Early Access profile still uses its original progress and rewards files. A named league starts with separate local files even when a character name matches a prior league. You can return to an older profile through the same selector. [GGG full-release FAQ](https://store.steampowered.com/news/app/2694490/view/698783137904199598)

Migration copies matching guide checkmarks and resume entries once. Permanent reward confirmations, including older checks made in the guide, and historical reward receipts stay in Early Access. Full Release has six checklist sections. Check the Act 5 and 6 rewards manually after using them. Review saved Interlude rewards in the migration preview. New profiles use new log lines for automatic tracking, so enter a supported zone after switching to get a fresh position.

If applying a starting point will rewrite existing destination progress, the preview names the recovery file. The overlay saves an exact copy before applying the change. The original Early Access profile stays available through **Continue saved route**. To recover a previous checkpoint from a recovery file, close the overlay and Settings, save a copy of the current `progress` file, then copy the previewed recovery file over the corresponding `progress` file in the app folder. Reopen the profile with **Continue saved route**. If the app reports that the saved progress changed, preview and save the selection again or choose **Discard queued change**.

For independent runs within the same edition and league, or to move a profile to another install, open **Campaign Profiles**. [Campaign profiles](campaign-profiles.md)

The local selection is stored in `campaign-edition.json`. Additional profiles keep their own `progress.<edition>.<league>.json` and `rewards.<edition>.<league>.json` beside the overlay. Existing visual settings, build links, and the selected log path are shared. Full Release has 98 pages across six acts. Browse by act, area or quest in Campaign Guide. The overlay follows supported zones as they appear in the local log. See the [campaign coverage notes](campaign-coverage.md).
