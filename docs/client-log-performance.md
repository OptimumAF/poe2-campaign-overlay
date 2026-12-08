# Windows campaign log performance

Run the benchmark from a Windows checkout using the pinned Rust toolchain.

```powershell
$env:TEMP = 'D:\Dev\_Temp'
$env:TMP = 'D:\Dev\_Temp'
cargo test --release --locked windows_client_log_budget -- --ignored --nocapture
```

The benchmark generates a 4,023-byte fresh log and a 35,700,759-byte history with three synthetic characters. It opens an append handle and writes another 306,190 bytes, with a fourth character's receipt near the start of the burst. The test compares the recovered receipts with the original full parser. It removes both logs and their checkpoints at the end. The output reports elapsed time, process CPU time, logical read bytes, and read operations from Windows process counters. Logical reads include reads served by the OS cache. Very short phases may register zero CPU at the counter's sampling resolution.

## Results

Measured on Windows 11 Pro 10.0.26300, Intel Core Ultra 7 270K Plus, Rust 1.93.1, using release builds and synthetic logs with a warm OS file cache. The baseline was `54135a0` with the same synthetic log generator. The updated run measured startup as loading the bundled guide and initializing the tracker, followed by the time from the first log poll to an actionable objective. These timings exclude process creation, waiting for PoE 2, and rendering. A native Windows HUD test separately draws the live objective on a GDI surface while reward history is still marked as checking.

| Fixture and phase | Baseline elapsed | Updated elapsed | Baseline logical read bytes | Updated logical read bytes |
| --- | ---: | ---: | ---: | ---: |
| Fresh tracker setup and first objective | 4.20 ms for objective | 0.98 ms combined | 4,087 | 4,087 |
| Large tracker setup and first objective | 4.38 ms for objective | 6.62 ms combined | 131,136 | 131,137 |
| Fresh initial backfill | 0.12 ms | 0.15 ms | 4,023 | 4,279 |
| Large initial backfill | 23.85 ms | 25.78 ms | 35,700,759 | 35,701,015 |
| Fresh unchanged relaunch backfill | 0.06 ms | 5.23 ms | 4,023 | 647 |
| Large unchanged relaunch backfill | 23.04 ms | 6.22 ms | 35,700,759 | 655 |
| Large append catch-up | 23.37 ms for reference full scan | 0.48 ms | 36,006,949 | 306,574 |

Large initial backfill used 141 read operations, down from 4,359. Large unchanged relaunch used four operations and registered 0 ms process CPU, down from 31.25 ms in the baseline. The idle worker check took 0.07 ms and issued zero data reads once the file was current. The first checkpoint write took 25.24 ms in this run and runs after the worker sends its results. On the small log, checkpoint validation took longer than the original scan and remained off the HUD thread. The original live reader skipped the receipt near the start of the large append, so the baseline append row uses the time a full reconciliation would have taken.

## Responsiveness budget

Use a 15 ms target for tracker setup and the first actionable objective on these fixtures, within a single Windows frame at 60 Hz. Keep log work on the HUD thread at 128 KiB of content per poll plus boundary checks. On the large fixture, target 100 ms for the first background scan and 15 ms with at most 4 KiB of reads for an unchanged relaunch. For a 306 KiB append, target 50 ms and 512 KiB of reads once the worker starts. Scheduling is separate. The worker and HUD poll every 350 ms, and the rewards view refreshes its local progress and status every 750 ms. These are investigation thresholds for a local run. Correctness tests assert byte ranges, ordered consumption, and equivalent receipts independent of timings.

Permanent Rewards displays a catch-up message while the background scan is in progress. Reopening the view reads the saved checklist and progress and requests the HUD's status. It does not rescan `Client.txt`. Profiles configured to read only live data still start at the end of the current file and keep their own progress. Subsequent appends on the same file are drained in order across polls. The history index drains an open file through a rename before processing its replacement. Previously confirmed receipts are retained after a truncation. Entries erased before any reader sees them cannot be recovered, and an in-place rewrite between polls can only be detected when the file metadata or sampled bytes change.

The versioned local checkpoint contains file identity, cursor and boundary fingerprints, the last confirmed character and zone context, and parsed reward IDs. It holds no raw chat, complete log data, or log path. A missing or invalid checkpoint falls back to a background scan. No live account or personal gameplay data was used in these checks.
