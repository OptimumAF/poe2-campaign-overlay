# Character Review

1. In Path of Building 2, import your character’s current gear and skills. Set the Main Skill to the one you use for damage. Save a separate XML build for this character.
2. Open **Settings → Character Review**. The overlay uses the character identified by the game log when available. Otherwise, enter a character name and choose **Use character**.
3. Choose **Use open PoB save** to link the build open in PoB2, or **Browse for XML…** to choose a save. The link is stored separately for each character in `character-review.json` beside the overlay executable.
4. Choose **Low damage** to review the main skill and support tradeoffs. Choose **Taking too much damage** to check resistances, empty gear slots, life or Energy Shield, possible rune and affix upgrades, and life costs.

The area level comes from the latest zone line in `Client.txt` for the running game. A level-up notice also lets the overlay flag a difference between the logged character level and the saved PoB level. The page checks the linked XML file every four seconds while open and shows when the file was last saved. **Refresh now** rereads it immediately. Re-import and save in PoB after changing equipment or skills in game. **Disconnect** removes the character’s link and keeps the underlying PoB file.

Suggestions use the active item set, enabled skill groups, and calculated totals saved by PoB. Compare suggested changes in PoB using the same enemy and skill setup. Check the item, mod availability, and gem requirements in game before spending currency. [Path of Building 2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2)
