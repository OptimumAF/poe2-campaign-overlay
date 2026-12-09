# Campaign Pace

Open **Settings → Overlay & Tracking → Campaign Pace**. **Show the level comparison on the HUD** adds one text line in both HUD modes. It works with Spoiler light. For example, **Char 29 (log) · Area 35 · −6 under** means your character is six levels below the area. The raw gap is character level minus area level. The target, XP estimate, and HUD line can each be turned off.

Character and area observations come from the current client log. Use **Use manual level** if the log has no level for your current character or if you need to correct it. The HUD marks that input as **manual**. The value lasts until you clear it, the next level-up arrives, or the login or watched log changes. If the evidence is missing or stale, the comparison shows that state and pauses **Use manual level**. An unapplied value stays in the form through a tracking gap and is cleared when tracking reports a different character. Towns still show observed levels.

## Personal target

Choose how close you want your character level to be to a combat area. The Settings report shows your chosen range and where you fall. For example, **Within 2 levels** at area 35 gives a character target of 33–37. This is a pacing preference.

## PoE 2 Early Access 0.5.5 kill XP estimate

Enable **Estimate kill XP for PoE 2 Early Access 0.5.5** when playing that patch family. The active guide must also be the bundled Early Access 0.5.5 route. The estimate applies to recognized combat campaign areas with both levels in 1–65. The log's area level serves as the baseline monster level. Towns, trial lobbies, unavailable evidence, and other guide revisions show an unavailable estimate. The percentage covers the level-gap effect for a typical kill. Monster-specific levels, party scaling, other bonuses and endgame modifiers are outside this model. [ExileDB 0.5.5 model and measurement notes](https://exiledb.com/tools/experience) [PoE 2 community experience formula](https://www.poe2wiki.net/wiki/Experience)

The full-XP band is `3 + floor(character level / 16)` on either side. The estimate uses `d = max(abs(area − character) − band, 0)` and the measured share `max(1%, ((character + 5) / (character + 5 + d^2.5))^1.3)`. Settings describes how far the area lies outside the band. Exile UI labels that offset positive when the area is too high and negative when it is too low. This offset can differ from the raw HUD gap in both sign and magnitude. [Exile UI v1.66.4 presentation](https://github.com/Lailloken/Exile-UI/releases/tag/v1.66.4)

| Character | Area | Raw gap | Area beyond the band | Estimated kill XP |
| --- | --- | --- | --- | --- |
| 29 | 25 or 33 | +4 or −4 | 0 | 100.0% |
| 29 | 24 or 34 | +5 or −5 | 1 level below or above | 96.3% |
| 29 | 23 or 35 | +6 or −6 | 2 levels below or above | 81.9% |

The same two-level excess can have a different percentage at another character level. The 0.5.5 model is specific to PoE 2.
