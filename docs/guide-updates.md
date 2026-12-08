# Guide Updates

Open **Settings → Campaign Guide → Guide updates**. **Check GitHub** checks for a correction pack for the active campaign edition. The preview shows its revision, source, coverage, corrected objectives and any provisional areas. Select **Apply revision** after reviewing it. The running overlay picks up the selected instructions on its next log poll. Stable objective IDs, saved checkmarks and the current guide page carry over.

Use **Previous revision** to roll back to the last verified pack, or to the bundled guide when no earlier pack is installed. **Use bundled guide** restores the instructions shipped with the app. The selected revision is cached locally for offline launches. A failed or interrupted check leaves the selected guide available. A guide launched explicitly with `--route` follows its local file.

For an offline import, download the published revision and copy its SHA-256 from the corresponding index. Paste the digest into **Offline pack SHA-256**, then choose **Preview local pack**. The app checks the exact bytes, game, edition and bundled route version. The preview identifies this as a local file. Verify its checksum against a source you trust. The current official index and numbered pack are available in [route-packs](../route-packs/).

To report a hint, open **Current objective** or select a search result, then choose **Report this step**. Type your correction and review the draft before choosing **Copy report**. The draft includes the route revision, stable objective or page ID, area, and the correction you type. Copying is local, so you choose where to share the draft.

## Publish a correction

Correction packs overlay text and provisional notices on the bundled route. Use them to fix instructions between app releases. Changes to route logic, area aliases, objective IDs and supported game versions use the normal app release process. Route IDs and the meaning of each field are documented in [Campaign route IDs](route-format.md).

1. Copy an existing pack under `route-packs/<edition>/` to the next unused revision file. Use `early_access` or `full_release` for the JSON edition and `early-access` or `full-release` for the folder. Match the exact bundled version string under `base_version`. Use UTF-8 and LF line endings.
2. Write original objective text under `objectives` using an existing stable ID. Use `provisional` with an existing page ID and a concise note where the instructions need further verification. Keep previous corrections you want to retain. Each numbered pack applies to the bundled route independently.
3. Hash the numbered file with `Get-FileHash -Algorithm SHA256 -LiteralPath '<pack file>'`. Update that edition's unnumbered index with the revision and digest. The current [Early Access index](../route-packs/early-access.json) and [revision 1 pack](../route-packs/early-access/1.json) show the format. Keep previously published numbered files immutable.
4. Run `cargo test --locked guide_update::tests` and `cargo test --locked replays_act_entrances` on Windows. The pack tests check the published bytes, supported schema and exact base edition, then replay all known bundled aliases against the corrected guide. Open an isolated copy of the overlay and verify the candidate's changed text and rollback before pushing. Use synthetic logs and saves.
5. Publish the index and its numbered file together on the official repository's `main`. The app reads those exact paths from GitHub over HTTPS after an explicit check. Verify the download and the displayed preview after publication.

Checks fetch only guide files from the official GitHub repository. They require neither a GitHub account nor a game account. Logs and saved progress stay local. The format is JSON data and supports plain text only. Unsupported or unknown fields fail validation.
