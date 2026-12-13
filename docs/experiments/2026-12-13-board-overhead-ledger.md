# Experiment ledger: ventop-ai overhead on the Ventuno Q twins (2026-12-13)

Branch `perf/board-overhead-2026-12-13`. Session 00:09 to 06:09 CEST, board budget 6 h.
Boards: `ventuno-one` (10.0.0.9) and `ventuno-two` (10.0.0.10), both kernel 6.8.0-1090-qcom, idle desktop (GNOME), no appliances running.
Baseline binary: v0.4.0 HEAD `abcb92a`, sha256 `8df108ad…7c27c` (same bytes as `/usr/local/bin/ventop-ai` on both boards).
Work folder on the boards: `~/develop/ventop-ai/exp-2026-12-13/` (`bin/`, `runs/`, `bench.py`). The installed `/usr/local/bin/ventop-ai` is not touched.

Rules for this run: light load only (one ventop-ai process per board at a time, no load generators), one ssh session per step, a watchdog agent samples both boards every 60 s.

## Harness

`docs/experiments/tools/bench.py <bin> <label> [--quick] [--only ...]`, stdlib Python on the board. Per binary, about 6 min:

| Test | What it measures |
| --- | --- |
| `oneshot--json`, `oneshot--oneshot` | 10 runs each: wall time, CPU time (wait4 rusage), max RSS, output bytes |
| `stream 1000`, `stream 200`, `stream 1000 --proc gnome-shell` | 60 s each: CPU % of one core, CPU ms per tick, bytes per tick, RSS and fds, max gap between lines |
| `mcp` (stdio) | `initialize`, then 30 rounds 1 s apart of `get_ai_diagnostics` + `get_telemetry_snapshot`: latency, response bytes, pretty vs compact text bytes, RSS and fds at start and end |
| `tui 160x48` | 60 s in a pty: CPU % of one core, bytes written to the terminal per second |

A/B method: base on one board and candidate on the other at the same time, then swap boards, so that board differences cancel out.
One experiment slot = one A/B swap = about 2 x 6 min = 12-15 min.

## Experiments

| # | Hypothesis | Result | Decision |
| --- | --- | --- | --- |
| B0 | Baseline v0.4.0, same binary on both boards | `--json` 386 ms wall, 112-115 ms CPU; `--stream 1000` 2.6-3.6 % of one core (26-36 ms CPU per tick); `--stream 200` 10.4-10.8 %; `--stream 1000 --proc gnome-shell` 13.5-14.4 % (135-144 ms per tick) and about 890 open fds; TUI 9.1-9.7 % and about 900 fds; MCP `get_ai_diagnostics` 36-41 ms median, `get_telemetry_snapshot` text 7.6 kB pretty-printed (5.4 kB compact) | reference |
| P1 | Where does a tick go? (profiling build, `docs/experiments/tools/profile.patch`, not committed) | Wall per tick at 1 s: power/fan hwmon 21 ms, thermals 10-13 ms, GPU DRM fdinfo 4-12 ms, NPU FastRPC scan 1-5 ms (68 ms every 15 s full sweep). One-shot: GPU /proc sweep 53 ms, FastRPC /proc sweep 19 ms, dpkg facts 10 ms. Per file: each EMC2305 fan register read burns 0.6-0.7 ms CPU (I2C busy-wait); INA232 reads 3-4.5 ms wall, 0.25 ms CPU; the 8 PMIC thermal zones 2.5 ms wall each (20 of the 22 ms for 48 zones) | targets for E1-E4 |
| E0 | MCP tool texts pretty-printed cost tokens | compact JSON: snapshot text 7.6 kB -> 5.4 kB (-29 %), diagnostics 0.97 kB -> 0.82 kB (-15 %) | commit `fe7ebdb` |
| E1 | sysinfo `multithread` (rayon) and the default process refresh waste CPU | A/B, boards swapped (base -> E1): `--stream 200` 8.75/9.49 % -> 3.97/3.84 %; `--proc` 142/134 -> 64/68 ms per tick; TUI 9.43/9.73 % -> 5.80/6.05 %; `--stream 1000` 16.8/27.9 -> 15.3/15.7 ms per tick; RSS with `--proc` 5.4 -> 3.7 MB. Open fds unchanged (about 880, held by sysinfo for /proc/<pid>/stat) | commit `c707700` |
| E2 | Fewer slow bus reads: fan RPM every 3 s, skip INA232 `in0` when `in1` exists, slow (>= 1 ms) thermal zones every 5 s | Interleaved on one board, MCP `get_ai_diagnostics` median 43-83 -> 18-20 ms, MCP process CPU (10 rounds) 220-485 -> 180 ms. With E3, A/B against E1 (boards swapped): `--stream 1000` 15.9/15.7 -> 11.9/10.4 ms per tick; `--stream 200` 7.7/7.8 -> 4.0/4.4 ms per tick (3.9 % -> 2.0-2.2 % of one core); MCP diagnostics 37/36 -> 17 ms (one A run read 46 ms; interleaved runs say that was noise), MCP snapshot 5.5 -> 2.5 ms; TUI 5.9 -> 5.4-5.5 % | commit `799f1c2` |
| E3 | GPU duty cycle: read fdinfo only of the DRM fds, not of every fd of every DRM client | Interleaved MCP check: 18-20 -> 15.5-16.7 ms on top of E2; MCP process CPU 180 -> 141-156 ms | commit `dd5c05d` |
| E4 | One-shot: run the first-call probes inside the 250 ms CPU window | wall 340 -> 250 ms, but the tool's own CPU then shows as board load (idle board: total 5.8 % instead of 3.8 %). Found a bug on the way: the first /proc/stat sample was dropped, so `--json` user/system/idle % were averages since boot (idle 99.6 % on any board) | rejected as is; E4b keeps only I/O-bound probes in the window, plus the since-boot fix |
| E4b | Only the I/O-bound probes (hwmon, thermal zones, MCU status) inside the window | Load reading honest again (idle board 3-4 %), wall 387 -> 354-364 ms, but CPU per one-shot 113 -> 126-139 ms on the same board (two short bursts around a sleep run at lower clocks than one burst; same work, more CPU-ms) | rejected: the goal ranks CPU first, and 25 ms of an agent turn does not matter |
| E4c | Keep only the since-boot fix | `--json` idle 99.6 % (since boot) -> 96-97 % (over the window); wall and CPU as E1 (384-387 ms, 114 ms) | commit `c23b880` |
| E5 | Merge the two /proc fd sweeps (GPU DRM clients, NPU FastRPC clients) of a one-shot | not tried: one-shot CPU is 114 ms, the agent path is MCP (2.5-17 ms per call) | skipped |
| N1 | NPU probes on the updated boards (`tools/npu_probe_check.sh`: llama-server, lab smoke model 270M Q8_0 on HTP0, 3 completions, 95 s at 1 s, board lock held) | Both boards: process found (name, model, HTP0, `/dev/fastrpc-cdsp-secure`, port, ctx); `engine_slots` states follow the requests (idle -> generating_tokens -> idle; a 0.3 s request can fall between ticks); VRAM 437-479 MB DMA-BUF as root, 238-261 MB RSS estimate as user; power +0.2 to +3.5 W while generating; NPU silicon 28-41 C. **GLINK IRQ/s was 0 on every tick, also while generating** | bug -> E7 |
| E7 | GLINK 0: `/proc/interrupts` is cut by the "fast read" (a short read was taken as EOF; procfs returns about 4 KB per read and the file is 20.5 KB, the CDSP line is IRQ 304) | procfs read to EOF: GLINK 0/s idle and with no job, 55-159/s while generating, bursts at model load/teardown. Stream CPU unchanged within noise | commit `9157939` |
| E8 | `--proc` still refreshes all 385 processes and 818 threads per tick and holds about 870 fds (limit 1024). Name pre-filter from `/proc/<pid>/{comm,exe,cmdline}` (re-checked after 5 s), then `ProcessesToUpdate::Some` for candidates + last matches | ventuno-two, stream 1000 `--proc gnome-shell,llama`, 2 interleaved rounds: 57/57 -> 27/27 ms per tick; fds 873/868 -> 80/80. Same tracked list, same start/exit events (`tools/proc_events_check.sh`) | commit `27ae8b3` |
| S0 | Base soak (`tools/soak.py`: stream 500 `--proc`, MCP stdio call every 2 s, TUI in a pty, 5 `/bin/true` per s) | Stopped by the watchdog alert after 4 min: the base `--proc` stream alone used 26 % of one core. RSS/fds flat for those 4 min | stopped |
| S1 | Leak soak 30 min, E7 on ventuno-one and E8 on ventuno-two (`tools/soak.py`, 1 sample/min) | MCP stdio (about 900 tool calls): RSS 3.0 MB flat, 79 fds, 1 thread. TUI: RSS 4.8 MB flat, about 890 fds flat. Stream 500 `--proc --summary`: RSS +20 kB/min on both, which is the `--summary` sample buffer (by design, every value kept for percentiles); fds flat (E7 886-894, E8 81). Stream CPU: E7 11.2 % -> E8 4.8 % of one core. No leak found | no change |
| F1 | Final A/B, base 0.4.0 vs 0.4.1, `bench.py --quick`, boards swapped (02:19-02:23) | Stream 1000: 33.7/33.4 -> 12.9/12.5 ms per tick (3.4 -> 1.3 % of one core). Stream 200: 11.5/11.9 -> 2.7/2.6 %. `--proc` stream 1000: 147/129 -> 31/30 ms per tick, fds 891/879 -> 81/80. TUI: 9.6/9.3 -> 5.5/5.5 %, RSS 6.6 -> 4.8 MB. One-shot `--json`: unchanged (about 114 ms CPU, 386 ms wall; now measured over a real window). MCP looked slower (diag 42/47 vs 37 ms), see F2 | - |
| F2 | MCP latency is bimodal in 0.4.1 (diag 18 or 41 ms per run; base always 37). Pinned A/B on ventuno-one, 2 rounds | Big core 0: diag 34.3 -> 15.8-16.2 ms, snapshot 4.0-4.1 -> 2.4-2.6 ms, CPU 208-220 -> 148-149 ms. Little core 5: diag 82-84 -> 46-48 ms, snapshot 13-16 -> 8-10 ms. The single-threaded process is placed on an A55 core by EAS in some runs; base's rayon threads also used the big cores. Not a regression; a little core is the right place for a monitor | accepted |
| E6 | HTTP MCP: an SSE subscriber blocks every other request | Confirmed on base: a `tools/call` POST times out (5 s) while one `/sse` client is connected. Fix (SSE on its own thread, at most 4 streams, then 503): POST answered in 3.3 ms, 5th stream gets 503, threads gone after disconnect (`tools/mcp_http_sse_check.py`, bound to 127.0.0.1) | commit `c52435a` |
