# README section 6 overhead: 0.5.1 (anchor), 0.6.0, 0.7.0 (2026-12-17)

Goal: numbers for README section 6 ("Measured Overhead Across Versions") for 0.6.0 and 0.7.0, measured
the same way as the 0.4.0-0.5.1 columns (rows V1 and M1 of `2026-12-13-soak-and-proc.md`), with 0.5.1
again in the same session as an anchor. Session 20:04-20:20 UTC (21:04-21:20 CET). Raw JSON lines,
run logs (with a `COND` line of conditions before and after each run), scripts and `summary.md`:
`runs-2026-12-17/V/`.

## Method

- Binaries: GitHub release packages `ventop-ai-v0.5.1-`, `-v0.6.0-`, `-v0.7.0-aarch64-unknown-linux-gnu.tar.gz`
  (`gh release download`), sha256 checked on the PC and again on each board, extracted into
  `~/develop/ventop-ai/exp-2026-12-17b/vX/`. `--version` printed 0.5.1, 0.6.0, 0.7.0. Package sha256:
  `0db81a2a…` (0.5.1), `3e50a661…` (0.6.0), `85ac6ea7…` (0.7.0). The 0.7.0 binary is byte-identical to the
  installed `/usr/local/bin/ventop-ai` (`070febda…`), which was not touched. In 2026-12-13 V1, 0.5.1 was
  the `052c` build of `8a38053`, the same code; today it is the release binary.
- Run 1 (table, as V1): `python3 -I bench.py <bin> <label> --quick` (all modes: one-shot x10, stream
  20 s each, MCP 10 calls per tool, TUI 20 s at 160x48 in a pty), not pinned. ventuno-one in order 0.5.1,
  0.6.0, 0.7.0; ventuno-two in order 0.7.0, 0.6.0, 0.5.1. Both boards at the same time (20:05-20:11 UTC).
- Run 2 (pinned MCP, as M1): ventuno-one only, `taskset -c <core> python3 -I bench.py <bin> <label> --quick --only mcp`
  (the whole harness pinned, the server inherits the mask), core 0 (A78C) and core 5 (A55), 2 rounds;
  round 1 order 0.5.1, 0.6.0, 0.7.0, round 2 reversed (20:11-20:15 UTC). `--quick` = 10 calls per tool:
  M1 does not say, but its process CPU (144-146 ms on core 0) fits 10 calls, not 30.
  "Server time" as in the README is bench.py's `lat_ms_med`: the client round trip (request written to
  stdin until the response line is read), with client and server on the same pinned core.
- Run 3 (noise check, not in the table): ventuno-two, one repeat of `--only stream` for 0.5.1, 0.6.0,
  0.7.0 (20:16-20:20 UTC), because run 1 gave 0.5.1 `--stream 200` 3.68 % on ventuno-two.
- Before each run: no other ventop-ai, llama, fio or stress process, load1 < 0.5 (`precheck` in
  `tools/common.sh`, wait up to 10 min). No wait was needed. `~/develop/.board-lock` held during the session.
- Table cells: `ventuno-one / ventuno-two`; fds and text bytes as a range over both boards (TUI fds over
  the 5 s and end samples), as in the README.

## Conditions

| | ventuno-one | ventuno-two |
|---|---|---|
| Kernel | 6.8.0-1090-qcom | 6.8.0-1090-qcom |
| Uptime at start | 53 min | 168 min |
| Load before runs | 0.01-0.34 | 0.05-0.47 |
| Fan (EMC2305 fan1) | 5284-5396 rpm, pwm1 0 | 2762-2824 rpm, pwm1 102 |
| Hottest thermal zone | 33.7 C | 35.5 C |
| GNOME | idle desktop (GDM autologin; gnome-shell 0-0.7 % between runs), no other ssh/tmux session | idle (gnome-shell 0-3 %) |
| CPU governor | schedutil (cpu0 max 2112 MHz, cpu5 max 1958 MHz) | same |
| `/data` | NVMe (Viper VP4000M 500 GB) mounted | same |

0.7.0 reads the NVMe and `/data` (drive list, 10 s NVMe thread); 0.5.1 and 0.6.0 do not.

## Run 1: table (README layout)

| Mode | 0.5.1 (today) | 0.6.0 | 0.7.0 |
|---|---:|---:|---:|
| `--stream 1000`: CPU ms per tick | 11.8 / 12.9 | 7.4 / 6.5 | 6.7 / 8.7 |
| `--stream 200`: % of one core | 2.4 / 3.7 | 1.1 / 1.3 | 1.4 / 1.4 |
| `--stream 1000 --proc gnome-shell`: CPU ms per tick | 17.2 / 19.1 | 8.6 / 9.2 | 8.8 / 9.7 |
| `--stream 1000 --proc gnome-shell`: open fds | 81 | 89 | 91 |
| TUI (160x48): % of one core | 3.0 / 3.4 | 2.7 / 2.6 | 2.8 / 2.8 |
| TUI: open fds | 466-473 | 474-485 | 475-488 |
| `--json` one-shot: CPU ms, median of 10 | 141 / 118 | 74 / 112 | 89 / 99 |
| MCP `get_telemetry_snapshot`: text bytes | 5,348-5,352 | 5,333-5,352 | 6,531-6,542 |

Run 3 repeat on ventuno-two (run 1 value in brackets): `--stream 1000` 12.8 (12.9), 7.7 (6.5), 8.3 (8.7)
ms per tick; `--stream 200` 2.57 (3.68), 1.31 (1.33), 1.36 (1.41) %; `--proc` 18.8 (19.1), 9.7 (9.3),
9.7 (9.7) ms per tick.

## Run 2: pinned MCP, ventuno-one

| MCP, server time (median) | 0.5.1 (today) | 0.6.0 | 0.7.0 |
|---|---:|---:|---:|
| `get_ai_diagnostics`, big core 0 | 13.7-14.9 ms | 7.3-7.6 ms | 7.9-8.6 ms |
| `get_ai_diagnostics`, little core 5 | 38.7-43.4 ms | 22.4-25.3 ms | 27.3-28.7 ms |
| `get_telemetry_snapshot`, big core 0 | 2.59-2.64 ms | 0.25 ms | 0.28-0.30 ms |
| `get_telemetry_snapshot`, little core 5 | 10.39-10.41 ms | 0.82-0.85 ms | 0.86-0.87 ms |
| MCP process CPU (10+10 calls), big core 0 | 140-144 ms | 64-66 ms | 70-72 ms |
| MCP process CPU (10+10 calls), little core 5 | 465-467 ms | 192 ms | 203 ms |

## 0.5.1 anchor: today vs 2026-12-13

| Value | 2026-12-13 (README) | today | Verdict |
|---|---:|---:|---|
| `--stream 1000` ms per tick | 12.7 / 13.1 | 11.8 / 12.9 (repeat 12.8) | same |
| `--stream 200` % | 2.6 / 2.6 | 2.4 / 3.7 (repeat 2.57) | same; 3.7 is a single outlier |
| `--proc` ms per tick | 18.0 / 18.0 | 17.2 / 19.1 (repeat 18.8) | same |
| `--proc` fds | 80-81 | 81 | same |
| TUI % | 3.2 / 3.2 | 3.0 / 3.4 | same |
| TUI fds | 461-462 | 466-473 | +5 to +11 (more pids or windows on the desktop; not a code change) |
| `--json` CPU ms | 114 / 115 | 141 / 118 | ventuno-one high; one-shot CPU depends on core placement (0.5.0 had 113 / 148 on 12-13) |
| snapshot text bytes | 5,371-5,379 | 5,348-5,352 | content-dependent, same |
| pinned diag, core 0 | 13.0-14.1 ms | 13.7-14.9 ms | same |
| pinned diag, core 5 | 47.1-49.2 ms | 38.7-43.4 ms | lower today (about -15 %) |
| pinned snapshot, core 0 | 2.7-2.8 ms | 2.59-2.64 ms | same |
| pinned process CPU, core 0 / 5 | 144-146 / 493-494 ms | 140-144 / 465-467 ms | same / about -5 % on the little core |

The anchor agrees within noise, except that the little core runs about 5-15 % faster today. That shift
applies to all three versions in run 2, so the comparison between versions holds.

## Notes

- Unpinned single runs vary by about 1-2 ms per tick with core placement (EAS): ventuno-two 0.6.0
  `--stream 1000` 6.5 then 7.7; 0.7.0 6.7 (one) vs 8.3-8.7 (two). One-shot CPU is bimodal: 0.7.0 on
  ventuno-one `--json` 89 ms but `--oneshot` 43 ms in the same run; 0.6.0 74 (one) vs 112 (two).
- 0.7.0 vs 0.6.0: no change beyond noise in stream, `--proc` and TUI. Pinned MCP: diagnostics +0.6-1.0 ms
  (big) and +3-5 ms (little), snapshot +0.03-0.05 ms, process CPU +6 ms (big) / +11 ms (little) for 20 calls.
  Snapshot text +1.2 kB (6.5 kB, the drive list), stream line about +1.2 kB per tick, diagnostics text 822 -> 1,101 bytes.
- fds: `--proc` stream 81 (0.5.1) -> 89 (0.6.0) -> 91 (0.7.0); TUI about +10 from 0.5.1 to 0.6.0, 0.7.0
  +0-3 more. One-shot `--json` wall time 353-416 ms (README: about 390 ms).
- Cleanup: `exp-2026-12-17b/` and the lock removed on both boards at 20:20 UTC, logged with lab-log
  (and the start at 20:04 UTC); no process of this session left running.
