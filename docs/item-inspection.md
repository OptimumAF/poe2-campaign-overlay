# Inspect a copied item

1. In the English PoE 2 client, hover over an item and use **Ctrl+C** for the normal copy or **Ctrl+Alt+C** for the advanced copy.
2. Open **Item Tools → Inspect Item** from overlay Settings or the waiting screen. Select **Paste item**, or press **Ctrl+V** while outside a text field. **Ctrl+Shift+I** explicitly inspects an item from anywhere on the page.
3. Read the fields on the left and the original copy on the right. Line references count from the first line of the copy. **Use in Smart Rolling** evaluates the saved target. **Compare this item** uses gear as a hypothetical candidate. **Check Waystone** or **Add to Waystone Check** sends the same inspected Waystone or Tablet to the map check.

The inspector supports rare weapons, armour and jewellery, Waystones, and standard Tablet text. Advanced copies can include affix tiers and group several lines into one modifier. Item level, Waystone tier, and affix tier are separate fields. Explicit, implicit, socket-derived, and enchantment lines stay distinct even when their wording matches. Missing values appear as **Unknown** where applicable, and unfamiliar lines remain visible in the copy and in the parsed result.

Each paste reads the clipboard once. The accepted copy stays in memory until you clear or replace it or close Settings. Use **Clear comparison** or **Clear items** to remove any copies you passed to those tools. A rejected paste leaves the last accepted item in place. The inspector writes no clipboard text to disk or to logs and works offline without a game account or a linked build.

In [Loot Filter Trace](loot-filter-trace.md), choose **Use inspected item** to start from the copied base, class, rarity and known item level. Enter any additional facts about the item as it appeared on the ground.

The parser tests use synthetic items based on published English copy formats. [Normal weapon copy](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/issues/350) · [Advanced weapon copy](https://forums.d2jsp.org/topic.php?f=126&t=109521270) · [Waystone copy](https://exilesfoundry.com/blog/poe2-waystone-mods-and-tiers/)
