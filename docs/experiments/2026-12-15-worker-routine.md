# Worker routine for the 2026-12-15 board optimization session

Every experiment worker reads this file first. The orchestrator's brief gives the experiment ID,
the hypothesis, the board(s), and the acceptance rule; this file gives everything else.

## Roles

- Orchestrator: assigns experiments, keeps at most 2 board workers at a time, never edits product code.
- Advisor (Fable): proposes experiments and decides keep/revert from the ledger rows only.
- Watchdog (Haiku): samples both boards every 60 s (`tools/watchdog.sh`, log in
  `runs-2026-12-15/watchdog.log`); alerts on CPU/GPU/NPU/MEM >= 85 % for 3 min, max thermal zone
  >= 85 C, an `exp-2026-12-15` process older than 15 min, a board unreachable, or the deadline
  (2026-12-16 10:03 local).
- Worker (you): builds, measures, reports. Commits code only when the brief says so.

## Repos and builds

- `D:/develop/ventop-ai` branch `perf/board-opt-2026-12-15`; `D:/develop/edgetop-core` branch
  `perf/core-opt-2026-12-15` (path dependency `../edgetop-core`).
- Never build from the shared working trees: other workers edit them. Build from a clean tree:
  `git worktree add <scratch>/<exp>/ventop-ai <commit>` and the same for edgetop-core as a sibling
  folder named `edgetop-core`, with its own `CARGO_TARGET_DIR`. Code changes for an experiment are
  made in your worktree on a branch `exp/<ID>`; when accepted, the orchestrator tells you to
  cherry-pick onto the session branch.
- Cross-build in WSL (README section 7): `cargo build --target aarch64-unknown-linux-gnu --release`.
  In PowerShell, quote WSL commands so `$HOME` is not expanded on the Windows side.
- Gates before any binary goes to a board: `cargo fmt --check`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test` (both repos when edgetop-core changes).
- Record every binary's sha256 and the commits it was built from.

## Boards

- ssh `ventuno-one` (10.0.0.9), `ventuno-two` (10.0.0.10). Work folder
  `~/develop/ventop-ai/exp-2026-12-15/` (`bin/`, `runs/<exp>/`). Never touch
  `/usr/local/bin/ventop-ai` (v0.5.1). Reference binaries already there: `bin/ventop-ai-051`
  (sha256 `dfba370d…c47c3`), `bin/ventop-ai-b0` (branch HEAD 65b1287 + edgetop-core c1e7a4d,
  sha256 `1a123c13…1f9e81`).
- Light load only: one ventop-ai process per board at a time unless the brief says interleaved;
  no load generators except `tools/npu_probe_check.sh` (it takes a board lock).
- Core types: cpu2-3 big (capacity 1024), cpu0-1 915, cpu4-7 little (446). Pin MCP latency runs
  with `taskset -c 2` (big) and `taskset -c 5` (little): unpinned MCP latency is bimodal.
- NPU (added 00:50): ventuno-two's CDSP is degraded since X29 (every llama-server launch fails in
  `fastrpc_mmap`, `fastrpc-cb compute-cb@2: failed to map buffer`), probably from sessions killed
  during or just after model load. Until the user recovers it: no NPU runs on ventuno-two. On
  ventuno-one: at most 5 llama-server launches per experiment, never kill a server before it has
  finished loading (wait for its HTTP port), stop it with SIGTERM and wait for exit, 10 s between
  launches; if one mapping failure appears, stop NPU work and report.
- Keep every run under 10 minutes. Kill what you started if it hangs. If the orchestrator sends
  STOP, kill your board processes at once and report.

## Methods and noise (from the 12-13 ledgers and B0)

- A/B: base on one board and candidate on the other at the same time, then swap.
  `bench.py <bin> <label> --quick [--only ...]`.
- INT: interleaved on one board, at least 2 rounds (3 for one-shot: its spread is about 15 ms).
- PIN: MCP pinned to cpu2 and cpu5; profile with `EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1` and
  `tools/profsum.py`.
- Default acceptance (2x noise, both boards agree in sign, parity clean): stream 1000 >= 0.8 ms per
  tick, `--proc` >= 1.5 ms per tick, TUI >= 0.4 pp, pinned MCP diagnostics >= 2 ms, snapshot
  >= 0.1 ms. Fewer fds or less RSS counts as a secondary win.
- Parity: `tools/parity.py` (both builds side by side), `tools/mcp_compare.py`, and
  `tools/proc_events_check.sh` when `--proc` code changes; `tools/npu_probe_check.sh` when NPU or
  GLINK code changes.

## Acceptance method from X03 on (Fable, 22:51)

- After B0 the remaining items are 0.25-1 ms per tick, below the bench noise. Judge each
  experiment on the pinned profile on one board: base and candidate interleaved, `taskset -c 2`
  AND `taskset -c 5`, `EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1`, 3 rounds x 60 s `--stream 1000`.
  Report per-occurrence cost and occurrence count of the target section, not only the mean.
- Guard: `bench.py --quick --only stream` and pinned MCP not worse than base beyond noise.
- Base binary: `ventop-ai-x02` (b0 + profiling hook, session branch with X02 commits). Build base
  and candidate yourself from worktrees so they differ only by your change.
- Every 3-4 accepted experiments the orchestrator runs a both-board swapped `bench.py` confirmation
  of the stacked result.
- No win may come from TTL aliasing with the 1000 ms tick (thermals 1000 ms, NPU list 1000 ms,
  GPU client list 2000 ms refresh every 2nd/3rd tick): compare occurrence counts.

## Approved behaviour trade-offs (user, 2026-12-15 22:12)

X06 (new-pid discovery gated by `/proc/loadavg` last pid), X12 (MCP reuses a snapshot younger
than about 250 ms), X14 (idle DRM clients polled every 2 s), X16 (FastRPC discovery gated on GLINK
activity) may be measured and kept if they win. State the staleness bound in the ledger row.

## Round 2 (user decisions, 2026-12-16 06:40)

- Base is now s3 (`bin/ventop-ai-s3`, sha256 `7f4051ce…4d15`, session `4b0d966` + edgetop-core
  `f17a8ea`), or the newest `sN` the orchestrator names in your brief.
- Approved: X26-B2 integrate (power = V x I); X26-a experiment (stopped-fan 5-channel scan every
  15 s, fan start may show up to 15 s late); stale-temperature fix experiment (cache lifetimes
  900/1900 ms instead of 1000/2000 ms); I2C autosuspend measurement on ventuno-one only: a
  temporary sudo sysfs write to `power/autosuspend_delay_ms` of the `a90000.i2c` controller,
  restored to its original value before the run ends (no udev rule, no persistent change);
  release prep after the experiments (version bumps chosen by cargo-semver-checks, release notes,
  file_cache size limit; never tag, never push).
- Rejected: X26-B1. Confirmed: X08 (5 s placement reuse, already in s3).
- ventuno-two was restarted by the user at about 06:40; N2 (07:39) was clean, so the ventuno-two
  NPU ban is lifted. Both boards: at most 5 llama-server launches per task, only through
  `npu_probe_check.sh`, stop and report at the first mapping failure.
- Hard stop for board work: 10:03.

## Round 3 (resume, 2026-12-16 17:55)

- The user freed both boards for "a couple of hours" at 17:55. Hard stop for board work: **19:45**
  (all our processes gone, rows committed). Base is s5 (`bin/ventop-ai-s5`, sha256 `29d6afc2…56f28`,
  session `85a38b3` + edgetop-core `f17a8ea`). The round 2 rules above stay in force except the
  10:03 deadline.
- Work follows the resume plan at the end of the ledger: X34t (temperatures-only 900 ms) on
  ventuno-one, R1 (file_cache limits) board check on ventuno-two, then release prep part 2 on the
  host.
- Watchdog: the repo `tools/watchdog.sh` (30-min kill on) run from a scratchpad copy whose only
  change is the deadline (19:45 local).

## Reporting

- Raw output: board `runs/<exp>/`, copied to `docs/experiments/runs-2026-12-15/<exp>/`.
- Append your row(s) to `docs/experiments/2026-12-15-board-opt-ledger.md` (columns: #,
  Hypothesis, Result, Decision; Decision = `pending Fable`). Stage only your own files.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push.
- Final report: what was built (commits, sha256), the numbers in a base vs candidate table per
  board and round, parity result, anything surprising, and your own verdict against the rule.
