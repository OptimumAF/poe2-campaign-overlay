# Check a Waystone and its Tablets

1. Open **Item Tools → Waystone Check** from Settings or the waiting screen. Copy an English Waystone in PoE 2 and select **Paste Waystone**. You can also choose **Check Waystone** from an inspected copy.
2. Copy each Tablet you plan to use and select **Add Tablet**, or use **Add to Waystone Check** on an inspected Tablet. The result shows the strongest matches first and lists every item checked below the evidence. You can remove the last Tablet or clear all items.
3. Select a profile or type a new name such as `Test Ranger / Poison / Set II`. Edit the rules and select **Check**. **Save profile** keeps the named profile for future use. Select the appropriate profile when you switch builds, characters or weapon sets.

Enter one rule per line. Use `avoid:`, `caution:` or `desirable:`, followed by part of the English modifier text. Put `{roll}` where a number appears in the copy for a numeric rule. Add `>`, `>=`, `<` or `<=` and a threshold after the text. Join conditions with ` & ` to require every condition across the pasted Waystone and Tablets.

```text
avoid: {roll}% less Recovery Rate of Life and Energy Shield >= 25 & {roll}% to Maximum Resistances <= -10
caution: patches of Ignited Ground
desirable: waystone drop chance
```

A match identifies the item, its copied line, and any roll and threshold used. Avoid takes precedence over caution and desirable matches. Unidentified items and lines outside the profile require review. The checker evaluates the copied text only. The included recovery profiles are starting points for English Early Access text. [Example of an English Waystone copy](https://exilesfoundry.com/blog/poe2-waystone-mods-and-tiers/)

## Copy a stash search

Select a rule in the search dropdown and choose **Copy search**. Paste it into the English game stash search to highlight items with matching tooltip text. An avoid rule highlights items you wanted to flag. This tool uses a conservative 50-character compatibility limit, including quotes and regex escapes. Thresholds, combined rules and phrases over the limit remain available in Waystone Check. [PoE 2 search syntax](https://mobalytics.gg/poe-2/profile/lolcohol/guides/poe-2-basic-regex-guide-and-the-search-bar)

Checks work offline without a build link, account or game log. The app saves profile names and rules locally. Pasted items stay in memory.
