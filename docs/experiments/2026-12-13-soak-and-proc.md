# Experiment ledger: 0.5.1 soak and `--proc` cost on the Ventuno Q twins (2026-12-13, afternoon)

Follow-up of `2026-12-13-edgetop-core-integration.md` (I8 and I9: `--summary` memory).
Session 15:07 to 16:45 CEST. Boards: `ventuno-one` (10.0.0.9) and `ventuno-two` (10.0.0.10),
idle GNOME desktop, load below 0.2 before each step, `~/develop/.board-lock` held for each step.
The installed `/usr/local/bin/ventop-ai` (0.5.0) was not touched; test binaries are in
`~/develop/ventop-ai/exp-2026-12-13/bin/`, raw output in `runs/s/`, `runs/p/` and `runs/ab/`.

Builds:

| Label | Source |
| --- | --- |
| `050` | v0.5.0 release binary (edgetop-core 0.2.1) |
| `051` | `a09ff71`, branch `chore/edgetop-core-0.3.0` (edgetop-core 0.3.0, compact summary record) |
| `052a` | `a23d212`, sysinfo 0.37 |
| `052b` | `c0caf61`, stable order of tracked processes |
| `052c` | `8a38053`, comm-only re-check of the `--proc` pid scan |
| `*prof` | the same plus the profiling patch (`tools/profile.patch`, extended: CPU time per section with `CLOCK_THREAD_CPUTIME_ID`); not committed |

## Results

| ID | Check | Result | Action |
| --- | --- | --- | --- |
| S1 | `--summary` soak, 30 min at 500 ms, `--proc gnome-shell`, a marker every 5 min, `050` and `051` side by side on ventuno-one (`tools/summary_soak.py`) | RSS growth from minute 2 to 30: `050` +65.7 kB/min, `051` +34.4 kB/min. fds 81-83, 1 thread, CPU 79 vs 75 s. Reports: same layout, 6 intervals each | edgetop-core 0.3.0 confirmed on the board |
| S2 | Same without markers, on ventuno-two | `050` +63.9 kB/min, `051` +18.7 kB/min (0.4.1 grew +20 kB/min) | - |
| S3 | `soak.py` 30 min with `051` on ventuno-two (stream 500 `--proc --summary`, MCP stdio, TUI) | stream +20.6 kB/min, MCP 3.36-3.39 MB, TUI 4.92 MB flat; fds flat (81-83, 79, 889-899) | - |
| S4 | What still grows without markers | The summary keeps every value of about 30 metrics (exact min, median, p90, max): about 160 B per tick by count, 19 kB/min at 500 ms, the measured rate. Constant memory would need approximate percentiles | open: a decision, not a bug |
| S5 | S1 reports name different processes (`gnome-shell` 264 MB vs `gnome-shell-cal` 20 MB) | Not from 0.3.0: the summary takes the busiest tracked process per tick, and on an idle board all matches are at 0 %, so `HashMap` order decides. `051` named the calendar server in 2 of 4 short runs | fixed `c0caf61`: CPU, then RSS, then pid. `052b` named `gnome-shell` in 4 of 4 |
| P1 | Profile of `051`, 75 s at 1 s, big core 0, ventuno-one | Plain stream: 9.5 ms CPU per tick (GPU 2.6, Hexagon 2.5 of which FastRPC scan 1.7, power/fan 1.8, GLINK 0.65, thermals 0.6, sysinfo 0.4). With `--proc gnome-shell`: 27.3 ms, of which the process refresh 15.8 ms | - |
| P2 | Split of the `--proc` refresh | sysinfo refresh of the 2 matched pids 11.9 ms every tick; `/proc` name scan 1.2 ms, plus 15.8 ms every 5 s (re-check of all 375 pids) | E9, E10 |
| E9 | sysinfo 0.32 walks all of `/proc` and every `task/` directory for `ProcessesToUpdate::Some`, then keeps the listed pids. 0.37.2 is the first release that reads only the listed pids (0.33-0.36 still walk; 0.37 needs Rust 1.88, 0.39 and 0.40 need 1.95). Threads not needed: placement is read from `/proc/<pid>/task`, the TUI table drops threads | A/B `bench.py --quick`, ventuno-one `051` first, ventuno-two `052a` first: `--proc` stream 30.9/29.7 -> 19.6/19.3 ms per tick; TUI 5.96/5.58 -> 3.24/3.31 % of one core, TUI fds 885 -> 465; plain stream 12.0/12.2 -> 12.75/12.7 ms per tick. The plain tick costs the same in the profile (9.44 vs 9.34-9.41 ms); start-up costs 3-6 ms more CPU (start + 2 ticks 73 -> 76 ms, one-shot `--json` 80 -> 86 ms), which a 20-tick run shows as about +0.3 ms per tick | commit `a23d212`; `rust-version` 1.80 -> 1.88 |
| E10 | The 5 s re-check reads comm, exe link and cmdline of every pid. An exec changes comm, so re-check by comm only | A/B, 2 rounds per board: `--proc` stream 19.5/19.2 -> 17.8/18.5 ms per tick (ventuno-one), 18.9/19.0 -> 18.2/18.0 (ventuno-two); plain stream unchanged. Exec check (`bash -c 'sleep 3; exec /tmp/xprobe 12'`, `--proc xprobe`): tracked 2.0 s after the exec in both builds, 2 runs each | commit `8a38053` |
| S6 | `soak.py` 15 min with `052c` on ventuno-two, compared with S3 over the same minutes 1-14 | RSS: stream +22.5 kB/min (`051` +19.4, the summary values), MCP 3.38-3.40 MB, TUI 4.58 MB flat. fds flat: stream 81-83, MCP 78-79, TUI 463-469 (`051` 889-899). CPU in minutes 1-14: stream (500 ms, `--proc gnome-shell,llama --summary`) 34.5 -> 17.8 s, MCP 9.9 -> 7.3 s, TUI 40.7 -> 23.5 s | no leak |
| V1 | All versions in one session for the README (16:48-16:56): `bench.py --quick` with 0.4.0 (`release/ventop-ai-0.4.0`, sha256 `8df108ad…`), 0.4.1 (`bin/ventop-ai-final`), 0.5.0 (release), 0.5.1 (`052c`); ventuno-one 0.4.0 first, ventuno-two 0.5.1 first. Raw: `runs/v/` | `--stream 1000` ms per tick: 41.2/34.9, 12.6/12.8, 12.3/12.2, 12.7/13.1. `--stream 200` % of one core: 6.4/9.5, 2.6/2.5, 2.5/2.6, 2.6/2.6. `--proc` ms per tick: 144/140, 29.5/30.8, 30.2/29.9, 18.0/18.0 (fds 881, then 80-81). TUI %: 10.0/10.2, 5.5/5.4, 5.3/5.5, 3.2/3.2 (fds 894-898, 887, 885-893, 461-462). One-shot `--json` CPU ms: 112/113, 131/115, 113/148, 114/115. Snapshot text bytes: 7,554, 5,343-5,348, 5,327-5,340, 5,371-5,379. MCP unpinned: diagnostics 50/41, 43/47, 24/20, 42/48 ms; process CPU 243/252, 349/340, 192/145, 309/381 ms (see M1) | README section 6 |
| M1 | V1 showed MCP for 0.5.1 slower than 0.5.0. Pinned A/B on ventuno-one (`taskset -c 0` big, `-c 5` little), 2 rounds | Big core: diagnostics 14.1/15.0 (0.5.0) vs 14.1/13.0 ms (0.5.1), snapshot 2.72/2.74 vs 2.77/2.73 ms, process CPU 144/145 vs 146/144 ms. Little core: diagnostics 48.7/42.9 vs 49.2/47.1 ms, snapshot 10.7/10.7 vs 10.6/10.9 ms, CPU 487/490 vs 494/493 ms. Equal: the V1 difference is where the scheduler placed the process (as F2 in the night ledger) | - |

## Not done

- The remaining plain tick (9.4 ms CPU at 1 s) is hardware reads that were tuned in the overnight
  session (E2, E3). The largest periodic parts are the GPU DRM client sweep and the FastRPC sweep
  (up to 19-20 ms once every 15 s).
- `--proc` thread placement reads `/proc/<pid>/task/*/stat` for every thread of every match (46
  threads for gnome-shell): about 2.5 ms per tick. Not tried.
- edgetop-core's summary report hard-codes mutop-ai's Intel wording ("P/Big", "LP-E/Little") in 8
  labels; ventop-ai 0.4.1 said "Big Cluster (A78C)" and "Little Cluster (A55)". Fixing it means a
  new `PlatformMetadata` field (breaking for every consumer), so it belongs with the MCP
  tool-description hook in the next edgetop-core release.
