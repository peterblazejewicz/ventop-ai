# Experiment ledger: ventop-ai board optimization on the Ventuno Q twins (2026-12-15)

Branch `perf/board-opt-2026-12-15`. Baseline round B0 measured at about 22:05-22:35 CEST.
Boards: `ventuno-one` (10.0.0.9) and `ventuno-two` (10.0.0.10), both kernel 6.8.0-1090-qcom, idle GNOME desktop, load below 0.2, no `~/develop/.board-lock`. Cores: cpu0-1 capacity 915, cpu2-3 capacity 1024 (big A78C), cpu4-7 capacity 446 (little A55); governor `schedutil`. Pinning below uses cpu2 (big) and cpu5 (little).

Binaries (in `~/develop/ventop-ai/exp-2026-12-15/bin/` on both boards; `/usr/local/bin/ventop-ai` was not touched):

| Label | What | sha256 |
| --- | --- | --- |
| `ventop-ai-051` | copy of the installed v0.5.1 | `dfba370d2293a826972e6925dd12388272711a65dfc81c41d0bc6a915ebc47c3` (same on both boards) |
| `ventop-ai-b0` | ventop-ai `65b1287` (E4) + edgetop-core `c1e7a4d`, aarch64 release, built in WSL Ubuntu-24.04 (rustc/cargo 1.99.0) | `1a123c136380d2d65846bb3d6879db6ff977bb2f68f20eab50669895be1f9e81` (same on both boards) |

The 5 commits since main (E1-E4 in ventop-ai, 1 in edgetop-core) were made without measurements. Labels `E1`-`E4` in this ledger mean those commits. New experiments of this session use `X01`, `X02`, ... to avoid the clash.

Work folder on the boards: `~/develop/ventop-ai/exp-2026-12-15/` (`bin/`, `tools/`, `runs/`; raw B0 output in `runs/b0/`). Another agent had earlier files there (`runs/B0.jsonl`, `E1..E4` files, `bin/ventop-e*`); they were not changed. Raw B0 output is copied to `docs/experiments/runs-2026-12-15/B0/`.

Rules: light load only, one ventop-ai process per board at a time (parity.py and mcp_compare.py run two builds at once by design, for about 20-60 s), no load generators, a watchdog samples the boards.

Build contamination check: another worker had uncommitted X02 edits in the shared trees between about 22:08 and 22:20. The b0 build ran 22:06-22:08 and `git status` of both trees right after the copy to the boards showed no modified tracked file. Cross-check: a clean `git archive` export of `65b1287` and `c1e7a4d` built in a separate directory gives a binary of identical size (1711352 B), with the same edgetop-core modules and no profiling-hook strings in either. The sha256 differs (embedded build paths differ), so byte identity was not shown; b0 is taken as the clean `65b1287 + c1e7a4d`.

Gates (WSL, on the tree as of the build): `cargo clippy --all-targets -- -D warnings` clean; `cargo test` ventop-ai 56 + 7 + 6 passed, edgetop-core 65 passed. `cargo fmt --check` FAILED on both: ventop-ai 31 diff hunks in 8 files (`cpu.rs`, `gpu.rs`, `power.rs`, `thermals.rs`, `fastrpc.rs`, `platform.rs`, `proc_scan.rs`, `sysinfo_ext.rs`), edgetop-core 2 hunks. (Style-only; ventop-ai was fixed in `cfc1648` afterwards.)

## Harness

Same as the 12-13 ledger: `docs/experiments/tools/bench.py <bin> <label> --quick` (20 s streams and TUI, 10 one-shot runs, 10 MCP rounds), `parity.py <base> <new> 20 --proc gnome-shell` (method of V1), `proc_events_check.sh`, `mcp_compare.py`. A/B: 051 on one board and b0 on the other at the same time, then swapped. Values below are `ventuno-one / ventuno-two` for each build, so 051 = (round 1 on one / round 2 on two) and b0 = (round 2 on one / round 1 on two).

## Experiments

| # | Hypothesis | Result | Decision |
| --- | --- | --- | --- |
| B0 | Branch HEAD (E1-E4 + core) against 0.5.1, `bench.py --quick`, boards swapped (`runs-2026-12-15/B0/r1_*`, `r2_*`) | Values `051 -> b0`, one / two. One-shot `--json`: wall 388/392 -> 401/367 ms, CPU 114.5/119.6 -> 114.7/93.7 ms (`--oneshot`: CPU 115.5/119.0 -> 76.6/91.5 ms; run-to-run spread is large). `--stream 1000`: 12.8/13.0 -> 8.9/9.4 ms per tick (1.28/1.30 -> 0.89/0.94 % of one core). `--stream 200`: 2.61/2.61 -> 1.74/1.71 % (5.22 -> 3.49/3.43 ms per tick). `--stream 1000 --proc gnome-shell`: 18.7/19.0 -> 13.3/13.8 ms per tick (1.87/1.90 -> 1.33/1.38 %). fds: plain stream 79 -> 88-89, `--proc` stream 81/80 -> 91/90, TUI 467/470 -> 476/478 (+9 each, one more fd per cached file). RSS at tick 5: 3.10 MB -> 3.10-3.13 MB; max RSS of the process 12.2-12.4 MB both. TUI: 3.44/3.23 -> 2.94/2.89 % of one core (RSS 10.3 MB both), tty bytes/s unchanged (2.6-3.2 kB). Max gap between stream lines: equal. MCP in the unpinned run (placement noise, see next row): diag 25.1/49.1 -> 16.8/20.7 ms, snapshot 4.1/11.4 -> 1.9/1.7 ms, process CPU 255/364 -> 134/129 ms | reference: b0 is 25-35 % cheaper in streams, 15-30 % in TUI |
| B0m | MCP latency pinned per core type, ventuno-one, 30 rounds, interleaved 051, b0, 051, b0 for each core, 2 rounds (`mcp30_*`) | Big core (cpu2), `051` vs `b0`: diag median 22.7/23.0 vs 20.8/19.7 ms (p90 43-46 vs 38-43), snapshot 1.71/1.77 vs 1.03/1.07 ms, process CPU (60 calls) 350/355 vs 242/244 ms. Little core (cpu5): diag 45.5/47.6 vs 38.8/38.2 ms, snapshot 10.7/10.9 vs 4.8/4.9 ms, CPU 1306/1318 vs 781/791 ms. The diagnostics median on the big core (22-23 ms for 051) is higher than M1/F2 of 12-13 (14-16 ms); the p90 is about 2x the median, so most of the time is in one tick-dependent part, not placement. A 10-round quick set is in `mcp_core*` | reference |
| V0 | Value parity 051 vs b0 (`parity.py` 20 s, `--proc gnome-shell`, both builds side by side, tolerance max(10 %, floor)), both boards (`parity_one.txt`, `parity_two.txt`) | Both boards: 318 fields in each build, none only in one; 246 of 246 numeric fields within tolerance; no string field differs. `mcp_compare.py` (ventuno-two): `tools/list` identical (4 tools), key sets of all 9 requests identical; snapshot text 5372 -> 5355 B, diagnostics 848 -> 818 B (value text only). `proc_events_check.sh --proc vtrackme` on both boards, both builds: started/exited events and the tracked list follow the process (start 2.0-2.5 s, exit 4.5 s, second process 5.5/6.5 s); b0 on ventuno-one saw the first start one 0.5 s sample earlier than 051 (sleep timing, same event sequence) | b0 matches 0.5.1 |
