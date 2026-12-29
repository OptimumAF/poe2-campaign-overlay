# Run Timer

Open **Settings → Overlay & Tracking → Run Timer**. Enter your character or a practice label, choose the campaign, and select **Start run** when you first control the character. Turn on **Show the timer on the PoE 2 HUD** for an extra line with the current split, active time, wall time, and any pause reasons. The line is off by default.

## Split points

| Campaign | Start | Splits and finish |
| --- | --- | --- |
| PoE 2 Early Access 0.5.5 | The Riverbank | Acts 1–4 end at first entry into Vastiri Outskirts, Sandswept Marsh, Act 4 Kingsmarch, and Interlude Kingsmarch respectively. Record one **Interludes** split when you unlock the Atlas, regardless of the order you played the Interludes. |
| PoE 2 Full Release 1.0 | The Riverbank | Log splits use Vastiri Outskirts, Sandswept Marsh, Kingsmarch, Oriath Harbour, All That Remains, The Ziggurat Refuge in order. Use manual splits for a different milestone. |
| PoE 1 ten-act campaign | The Twilight Strand | Acts 1–9 end at the first entry into the next act's entry area. Act 10 ends when you first enter Karui Shores. Keep Settings open while timing PoE 1. |

For either bundled PoE 2 edition, attach a working game log to the overlay, enter a zone, and enable **Split from the game log**. For PoE 1, Run Timer looks beside the running game's executable for its local `Client.txt`. Automatic splits use live, ordered area IDs from the log, independent of guide paging. The IDs identify an area entry. Use a manual split if you want to time a different milestone or passed the handoff without recording it. [Early Access Interludes](https://www.poe2wiki.net/wiki/Interludes) · [PoE 1 Act 2 entry](https://poedb.tw/us/The_Southern_Forest) · [PoE 1 Act 6 entry](https://poedb.tw/us/Lioneyes_Watch) · [Karui Shores](https://poedb.tw/us/Karui_Shores)

Use **Split** to record the current segment and **Undo last split** to correct it. Undo marks the run corrected. On a log-assisted run, manually recording a normally automatic milestone also marks it corrected. **Save run** archives a completed run, and **Save partial** keeps a run you stopped early. If your log becomes unavailable, **Switch to manual splits** keeps the recorded splits, turns off game-based pauses for the run, and marks it corrected.

## Timing and comparisons

**Wall time** runs from Start to the final split, or to Save partial. **Active time** subtracts every paused interval once. You can explicitly pause, pause after a period of Windows keyboard and mouse inactivity, pause when the tracked game loses focus, or exclude recognized personal hideout areas. Game focus and hideout options require an attached log when you start. **Resume run** clears an explicit pause or interruption. Automatic reasons continue to apply until their conditions clear. Timings include loading unless a pause applies, and log splits use the receipt time sampled by the app.

Keep the overlay running for PoE 2 or the Settings window open for PoE 1 and offline timing. Run Timer periodically saves the active run. On restart, it marks time after the last recorded checkpoint as interrupted and includes it in wall time. Rotation, a login boundary, a different detected character, or a skipped log milestone can require an explicit resume. Replayed log events never backfill splits.

Choose a run under **View run**. **Compare with** shows only completed, uncorrected, uninterrupted runs under the same campaign, route version, league, preset, deferred objectives, and timing rules. The default picks the lowest active time, using wall time to break ties. For example, if Act 1 took `02:14` in the current run and `02:09` in the reference, the report shows `00:05.000 slower` for Act 1. The PoE 2 HUD shows the active run. Settings keeps the full splits and the PoE 1 clock.

## Export

**Export runs as CSV** writes a UTF-8 file with per-act rows and one `Overall` row per run, including partial runs and a current unfinished run. Values ending in `_ms` are milliseconds. `paused_ms` is the union of pause reasons, so `active_ms = elapsed_ms − paused_ms`. Explicit and interrupted pause columns can overlap. The file records the game, edition, route, run ID, character, campaign slot and linked build when available, timing policy, recorded split source, and correction status. Text is quoted, and text that spreadsheet software might read as a formula gets a leading apostrophe.

Run Timer reads local logs and keeps its records in `campaign-runs.json` beside the overlay executable. Exported files can include your character and build labels. Review those fields before sharing.
