# Diagnose a skill's Spirit reservation

1. Open **Item Tools → Spirit Check**, enter your character name, and choose the weapon set you are checking.
2. Enter the skill, its base reservation, your Spirit sources, and the reservations for other active skills in that set. Leave unknown values blank. If the game shows an effective cost for the selected skill and set, enter it under **In-game cost**.
3. Select **Calculate**. The breakdown shows how much Spirit is free, what the selected skill needs, and what is left after activating it. Attribute shortfalls, weapon restrictions, and support compatibility appear separately.
4. Select **Try a change** to make a separate copy of this set's inputs. Its observed skill cost starts blank so your changes can affect the estimate. Use **Show entered setup** to return to your original input. The notes and previews stay in the Settings window for this session.

## Entering the facts

- Enter **Total Spirit** if you know the in-game total, or enter the quest, gear, and other contributions. Enter `0` for a source you confirmed is absent. The entered total takes precedence over the source sum.
- **Reserved Spirit** is the amount used by your other skills. You can instead add lines like `Reserved: Herald of Ice = 30`. Use the observed total if your list is incomplete. Exclude the skill you are testing from both.
- For costs, use the Spirit-specific adjustments. **Flat adjustment** adds to the base. **Cost multiplier %** is the combined multiplier as a percentage, so `110` means 1.10×. **Increased** and **More** fields take signed percentages. Enter less efficiency as a negative number in **More efficiency %**. Blank adjustments use neutral values.
- **Attributes** and **Required attributes** take three values in Strength, Dexterity, Intelligence order. For a weapon restriction where any one type qualifies, enter comma-separated equipped and allowed types using the same spelling. Use **Any** for an unrestricted skill. **Support status** accepts `none`, `compatible`, `incompatible`, or `unverified`. Add the support or requirement details after a comma.

This example models a 0.5.5 setup with 33 free Spirit and a calculated cost of 35. Removing the less-efficiency modifier in a preview changes the calculated cost to 28. [Original Ghost Dance troubleshooting discussion](https://www.reddit.com/r/PathOfExile2/comments/1wm7j14/how_is_my_spirit_still_not_enough_im_not/) · [Trusted Kinship game data](https://exiledb.com/passives/trusted-kinship)

```text
Skill: Ghost Dance
Quest Spirit: 30
Gear Spirit: 33
Other Spirit: 0
Reserved: Other active skill = 30
Base cost: 30
Increased efficiency %: 8
More efficiency %: -20
Allowed weapons: Any
Support status: none
```

The 0.5.5 flat-reservation calculation uses PoB2's nearest-whole-Spirit rounding. If rounding up would change whether the skill fits, the breakdown asks for the in-game cost. When both values are supplied, it shows any difference and uses the in-game value for the budget. For conditional mechanics or costs such as companion counts, enter the observed amount and document what is uncertain under **Unverified interaction**. [Pinned PoB2 reservation implementation](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/blob/97b8e1d340ec2a498ac15818885033a1c6370236/src/Modules/CalcDefence.lua)
