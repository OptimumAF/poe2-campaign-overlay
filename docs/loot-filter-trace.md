# Trace a loot filter

To keep wanted drops visible in a separate filter, choose [Protect wanted bases](filter-protection.md).

1. Open **Item Tools → Loot Filter Trace** from Settings or the waiting screen.
2. Choose **Open filter** and select a local PoE 2 `.filter` file.
3. Use **Paste item**, **Use inspected item**, or enter the drop facts by hand. Leave uncertain values as `?`. Set **AreaLevel** to the level of the area where the item dropped, and **ItemLevel** to the item's own level.
4. Select **Trace filter**. The result gives the final visibility, the source of each supported style, and the evaluated rules in file order. Changing a fact clears the previous result. Trace the new facts before pinning it. If you change the copied item’s base, class, or rarity, the result uses the entered identity. **Inspect source** still opens the original copy.

```text
BaseType: Test Dualstring Bow
Class: Bows
Rarity: Rare
AreaLevel: 70
ItemLevel: 73
Identified: False
```

Use the facts at the time of the drop. For example, a copy made after identification supplies the base and class, while the original identification state stays unknown until you enter it. A copied affix cannot establish whether a modifier-name rule could match the original drop.

## What the trace can resolve

- **Show** and **Hide**, rule order and **Continue**. Earlier matching blocks can supply styles that carry forward. Later matching blocks replace the styles they set. A filter with no matching block shows the item by default. [Grinding Gear Games filter reference](https://www.pathofexile.com/item-filter/about) · [PoE 2 item filter wiki](https://www.poe2wiki.net/wiki/Item_filter)
- Base and class lists, rarity comparisons, numeric conditions such as area level, item level, stack size and Waystone tier, and manually entered flags such as identification or corruption. **Unknown** means missing facts or unsupported syntax can affect the result. See the possible match and missing condition in the trace.
- Label colours and font size, minimap icons, beams, built-in alerts and drop-sound flags. Custom audio availability stays unknown. The tracer reads no sound files.
- Relative `.filter` imports from the selected filter folder. An absent **Optional** import is skipped. Missing required imports and references outside that folder are reported as unresolved. The app reads the selected filter tree on demand. Filter and item text stay local.

The trace models a subset of the standard PoE 2 filter language. It reports filter visibility and styling separately. For example, a **Show** block can still set a transparent label. Confirm patch-specific syntax and rendering in the game when those details matter. [NeverSink’s PoE 2 Regular filter](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2/blob/1fc5b3ab99644388263fc991f832d9fac24a1f5d/NeverSink%27s%20filter%202%20-%201-REGULAR.filter)
