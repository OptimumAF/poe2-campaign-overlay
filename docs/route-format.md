# Campaign route IDs

The overlay uses a route's `family` and `edition` to choose which progress to load. Use the same values for revisions and translations that should share checkmarks. Use a new edition for a separate release track and a unique family for an independent custom route. The `version` label describes the revision. Changing it leaves the save scope intact.

Keep each page's `id` and every step and optional reward `id` stable when changing text, translating a guide, replacing game area aliases, or moving entries. Use lowercase ASCII letters, digits, hyphens, or underscores. Give a new task a new ID and retire obsolete IDs without reusing them. Step and optional reward IDs must be unique across the pack. The overlay validates duplicate IDs, unknown references, and prerequisite cycles before loading a route.

Use IDs in `after` and `hide_after` to reference other objectives. Use page IDs in `enter`, `destination`, and `next` to keep links valid across game alias changes. The `areas` list remains the connection to area identifiers from the game log.

Mark a detour inside `steps` with `"optional": true` to give campaign tasks priority in the HUD. An authored page `next` sets the travel hint once required objectives are done. Without `next`, the HUD can keep the destination of the last visible, checked campaign objective.

Use the optional route-level `coverage_notice` for release coverage and a page's optional `review_notice` for a specific uncertainty. The overlay displays both below the guide steps. Each accepts one line of up to 72 characters.

The v0.1.0 key map records the original English text and area aliases from the released bundled route. Keep it frozen. The overlay upgrades old saves against this map, including per-character and shared progress. Old saves have no route identity. Only exact matches to the released keys migrate automatically, and unmatched entries stay in the local save for review.

If a revision omits a saved page or detour, open **Settings → Saved Progress** to find its ID. The guide can still follow recognized zones or be browsed manually. The overlay keeps the original location until you browse to another page, pin a new location, or follow a recognized zone. Restoring the same page ID during that time brings back the saved location. Restoring a pinned page brings back the pin unless you replaced it with a new one.

Old custom packs with no family or edition still load. Each uses its own content-based save scope, with stable IDs and an explicit family and edition needed to carry progress across pack edits. Give a revised custom pack explicit IDs before starting a new campaign on it if you want progress to survive later edits.
