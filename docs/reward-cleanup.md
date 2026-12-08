# Reward Cleanup

Open **Permanent Rewards**, choose a character, and select **Plan cleanup trip**. Filter by campaign act or benefit. Select a trip to see its starting waypoint, alternate approach, and what grants each reward. The summary counts confirmed rewards in the current filters and shows how many completed choices remain unknown.

**Pin trip to HUD** shows the first unconfirmed stop. Visiting its zone leaves the reward unconfirmed. A recognized grant for the character advances the trip. If the log cannot confirm the claim, use **Record stop claimed** after using the reward item or receiving the permanent effect. For a choice, use **Permanent Rewards** to record the benefit you received. Inspect the reward marker on the act map and look for an unused quest item when returning on a character with an incomplete log.

**Defer trip** keeps the stops for this character and restores the previous guide. Reopen the saved trip to resume or clear it. Completing or clearing a trip also restores the guide. The overlay remembers the guide page across character changes and restarts. A character already in the Atlas returns to the Atlas view. Check the game map for waypoint unlocks before travelling. The overlay reads zone and grant events, and a recorded visit may have happened without touching the waypoint.

## Reconciling an older character

If older log entries are missing, open **Permanent Rewards** for that character and use **Plan cleanup trip**. Compare the unconfirmed stops with the reward markers on the act map and any unused quest items in the character's inventory. Record only the permanent effects you can verify in game. If you know a choice was claimed and its exact benefit is still unclear, record it as **Choice unknown**.

### Character-export review for issue #29

As of December 8, 2026, this review found no supported player download that preserves the original quest-stat response and its character identity. The overlay uses the local reward checklist and cleanup trip for reconciliation. The review covered PoE 2 Early Access 0.5.5, the current GGG public API documentation, and PoB2 v0.24.0.

| Source | Finding |
| --- | --- |
| Official PoE 2 account API | A character-detail request for the `poe2` realm can include the optional `character.passives.quest_stats` field. It requires the `account:characters` scope through a registered OAuth app. GGG's developer overview currently says new registrations are paused. The published data exports cover the passive tree, which describes game data shared by all players. [Character endpoint](https://www.pathofexile.com/developer/docs/reference#account-characters) · [Character schema](https://www.pathofexile.com/developer/docs/reference#type-Character) · [OAuth registration](https://www.pathofexile.com/developer/docs#getting-started) · [Public data exports](https://www.pathofexile.com/developer/docs/data) |
| Path of Building 2 v0.24.0 | Character import uses the API quest stats to populate editable build configuration. XML saves and share codes serialize that configuration. An imported character and a theorycraft can therefore produce the same saved reward settings. Use those values as a manual comparison alongside what the game shows. [Quest-stat import](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/473b801a0c64ab8d735f92077334e49134c4c8c5/src/Classes/ImportTab.lua#L829-L922) · [Configuration saving](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/473b801a0c64ab8d735f92077334e49134c4c8c5/src/Classes/ConfigTab.lua#L1000-L1021) · [Share code export](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/473b801a0c64ab8d735f92077334e49134c4c8c5/src/Classes/ImportTab.lua#L132-L141) |
| In-game Build Planner v1 | The file describes a planned build, including passive allocations, gem choices, and inventory hints. The format has no earned quest receipt field. [Build Planner format](https://www.pathofexile.com/developer/docs/game#buildplanner) |

A future import needs a supported export and a sanitized sample tying the original stat lines to the owner, character, PoE 2 realm, and game version. Verify a match against the reward catalog for that exact version. Keep existing confirmations and leave unresolved rewards open when a stat is absent. Shared totals stay unresolved when multiple quests can produce them. For example, both the Gembloom Skull and the Gemrot Skull grant 30 Spirit. [Early Access reward reference](https://exiledb.com/tools/campaign)

## Route coverage

The directions are written for Early Access 0.5.5 and checked against published area, quest, and item references. The Full Release profile shows them as Early Access reference material and excludes the Interlude trips. The Isle of Kin Sulphite Potion has an unverified route in the planner because Early Access sources disagree about its availability. Check the game before confirming it. [0.5.5 reward reference](https://exiledb.com/tools/campaign)

| Coverage | Reference |
| --- | --- |
| Act 1 waypoints, Una's Hut, Candlemass | [PoE2DB Act 1](https://poe2db.tw/us/Act_1) |
| Crowbell, the Freythorn entrance, and the final Ritual | [Hunting Grounds](https://www.poe2wiki.net/wiki/Hunting_Grounds) · [Freythorn](https://www.poe2wiki.net/wiki/Freythorn) |
| Act 2 waypoints, the Relic Altar, and Deshar rewards | [PoE2DB Act 2](https://poe2db.tw/Act_2) |
| Act 3 waypoints, Servi, the Oubliette, Ignagduk, and the Sacrificial Dais | [PoE2DB Act 3](https://poe2db.tw/us/Act_3) · [Corpse-snake Venom](https://www.poe2wiki.net/wiki/Corpse-snake_Venom) · [Jiquani's Machinarium](https://www.poe2wiki.net/wiki/Jiquani%27s_Machinarium) · [The Azak Bog](https://www.poe2wiki.net/wiki/The_Azak_Bog) |
| Act 4 islands, the Silent Hall, the tattoos, and Dark Mists | [PoE2DB Act 4](https://poe2db.tw/us/Act_4) · [Eye of Hinekora](https://www.poe2wiki.net/wiki/Eye_of_Hinekora) · [Trial of the Ancestors](https://www.poe2wiki.net/wiki/Trial_of_the_Ancestors_%28quest%29) · [Passive points in 0.5.5](https://raiddex.com/en/path-of-exile-2/guides/passive-points-from-quests) |
| Interlude transitions, hand-ins, and item use | [Interlude area connections](https://www.poe2wiki.net/wiki/Interludes) · [PoE2DB Interludes](https://poe2db.tw/us/Interlude) · [Molten One's Gift](https://www.poe2wiki.net/wiki/Molten_One%27s_Gift) · [Siege of Oriath](https://poe2db.tw/Siege_of_Oriath) |
