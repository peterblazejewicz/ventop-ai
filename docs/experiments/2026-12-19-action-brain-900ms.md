# Action Brain snapshot lifetime 900 ms (2026-12-19)

Branch `fix/review-findings-2026-12-18`, task T26 (B2, Action Brain lifetime). The Action Brain
snapshot cache in `src/action_brain.rs` used a 1000 ms lifetime. Stamped after the read and
checked against a 1 s tick, it stayed valid on about half the ticks where it should have expired
(see `tick_cache` and the X34 / X34t rows of `2026-12-15-board-opt-ledger.md`), so the snapshot
and its CAN byte counters refreshed on only 34-37 of 59 ticks. The change sets the lifetime to
`tick_cache::ONE_TICK` (900 ms), as X34t already did for the thermal caches.

## Pass criteria (spec revision 3, confirmed by the maintainer at this step)

- `action_brain.read` runs on at least 57 of 59 ticks in every new run.
- Added cost, mean of 2 rounds: at most +0.15 ms CPU per tick on cpu2, +0.40 ms on cpu5.

## Setup

- ventuno-one (Ubuntu 24.04.5, kernel 6.8.0-1090-qcom), idle (load 0.08), installed 0.7.0 not used.
- base: `29fbb54` (fix branch head before T26), aarch64 release, 1,842,888 B, sha256
  `63e9d7f49a10d7ef25012b6062611a85437d264339fdcd32937ce9e4d77b98f9`.
- new: base + the T26 change, 1,842,888 B, sha256
  `2d009b589cca5978b8cb31c7a120ba693a5855e8edad25b9abc3700e91a743b3`.
- Each run: `EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 taskset -c <2|5> ./<bin> --stream 1000
  --duration 60 >/dev/null 2>prof.ndjson`; 60 dumps, the first (cache-filling) tick dropped, so
  59 ticks. Order: r1 base c2, new c2, base c5, new c5; r2 new c2, base c2, new c5, base c5;
  15:24-15:32 CEST. Board writes: the 8 profile files, 1,149,222 B; the folder
  `~/develop/ventop-ai/exp-2026-12-19-t26/` was deleted after the files were copied back.

## Results

| Build | CPU | Round | `action_brain.read` ticks | its CPU per tick (us) | process CPU per tick (us) |
| --- | --- | --- | --- | --- | --- |
| base | cpu2 | r1 | 37 of 59 | 131.8 | 4605.6 |
| base | cpu2 | r2 | 35 of 59 | 123.6 | 4623.1 |
| new | cpu2 | r1 | 59 of 59 | 205.6 | 4640.4 |
| new | cpu2 | r2 | 59 of 59 | 206.6 | 4606.3 |
| base | cpu5 | r1 | 34 of 59 | 340.3 | 14211.3 |
| base | cpu5 | r2 | 34 of 59 | 328.8 | 14440.5 |
| new | cpu5 | r1 | 59 of 59 | 567.4 | 14272.4 |
| new | cpu5 | r2 | 59 of 59 | 539.1 | 14184.8 |

- Refresh: 59 of 59 ticks in all 4 new runs (base 34-37).
- Added `action_brain.read` CPU, mean of 2 rounds: **+78 us per tick on cpu2, +219 us on cpu5**,
  within the limits (+150 / +400) and close to X34 (+98 / +266).
- Process CPU per tick moves +35 / -17 us (cpu2) and +61 / -256 us (cpu5) between the rounds: the
  run-to-run spread is larger than the section's added cost, so the whole-process number shows
  no measurable change.

## Verdict

Pass. T26 is committed with the 900 ms lifetime.
