# 2026-12-13 — ventop-ai 0.5.0 on edgetop-core 0.2.0

Follow-up of `2026-12-13-board-overhead-ledger.md`. Goal: move the board-independent fixes of
ventop-ai 0.4.1 into the shared library edgetop-core, make ventop-ai use the library instead of
its own copies, and measure again on the two Ventuno Q boards.

Branches (local, not pushed):

| Repository | Branch | Commits |
| --- | --- | --- |
| edgetop-core | `fix/board-overhead-2026-12-13` (merged, `v0.2.0`), then `fix/summary-memory-0.2.1` | procfs read to EOF; threaded SSE + compact MCP JSON; `attach_events`; `Snapshot: Serialize` only (0.2.0); MCP payload hooks |
| mutop-ai | `chore/edgetop-core-0.1.3` | test parses MCP JSON; lock edgetop-core 0.2.0 |
| ventop-ai | `feat/edgetop-core-0.5.0` (from `perf/board-overhead-2026-12-13`) | file cache + inference from edgetop-core; platform on edgetop-core; docs; 0.5.0 |

## What moved

| ventop-ai 0.4.1 | 0.5.0 |
| --- | --- |
| `src/file_cache.rs` | `edgetop_core::file_cache` (re-exported as `crate::file_cache`) |
| `src/hexagon/inference.rs` | `edgetop_core::inference` (re-exported as `hexagon::inference`) |
| `src/main.rs` argument parser | `edgetop_core::cli::parse_args` |
| stream loop, `StreamOptions` | `edgetop_core::stream::run_stream` (main.rs keeps the Ctrl-C flag) |
| `src/snapshot/summary.rs` | `edgetop_core::summary` via `VentunoPlatform::extract_summary_sample` |
| `src/mcp.rs` servers | `edgetop_core::mcp`; diagnostics moved to `src/diagnostics.rs` |
| `print_schema` | `SCHEMA_FIELDS` + `edgetop_core::schema` |
| `print_oneshot_snapshot` | `snapshot::format_oneshot` |

## Expected differences (to confirm on the boards)

- Unknown option: `error: unexpected argument '--x' found`.
- `--summary` report and `--schema` table: edgetop-core layout (temperatures alphabetical).
- `ventop://diagnostics/live` resource: null fields left out.
- NPU engine metrics from edgetop-core's slot parser (latched decode/prompt rates).

## Checks on the boards (11:43-12:05, both boards idle before, load < 0.3)

Builds: `ventop-ai-final` = 0.4.1 (`db6d1d1`), `ventop-ai-050` = 0.5.0 (`c6ed471`, edgetop-core 0.2.0),
`ventop-ai-050b` = 0.5.0 + `23a6648` (I2/I3 fixes), `ventop-ai-050c` = 0.5.0 on edgetop-core 0.2.1.
Raw output on the boards: `~/develop/ventop-ai/exp-2026-12-13/runs/i/`.

| ID | Check | Result | Action |
| --- | --- | --- | --- |
| I1 | Value parity 0.4.1 vs 0.5.0, 30 s at 1 s, `--proc gnome-shell` (`tools/parity.py`) | Both boards: 28/28 ticks, 320/320 fields, no field in only one build, 248/248 numeric fields within tolerance | - |
| I2 | MCP answers, 3 rounds (`tools/mcp_compare.py`) | Same tools, arguments and result keys. Tool descriptions are edgetop-core's generic text: `tools/list` 1349 -> 1226 B; the `include_raw_thermals` text no longer says the default is false (it still is). Snapshot +50 to +145 B: `tools/mcp_field_diff.py` showed f32 fields printed as f64 (`63.8` -> `63.79999923706055`), from the `serde_json::Value` in the payload hook. Latency: 1 to 40 ms either way, bimodal as in 0.4.1 (core placement) | fixed `23a6648`: with 050b the snapshot is within 6 B of 0.4.1 and no field differs in length. Descriptions: follow-up |
| I3 | `--summary`, 15 s side by side | Same numbers. Layout from edgetop-core: `Big/Little Cores Load` instead of `Big/Little Cluster (A78C/A55)`, `(C)` instead of `(°C)`, temperature rows alphabetical, `Active Hexagon v75 HTP NPU Share`. Temperature names had become `GPU`, `NPU`, `RAM`, `PMIC` | names restored in `23a6648` (`GPU Adreno`, `NPU Hexagon`, `RAM LPDDR5`, `PMIC / Board`) |
| I4 | `--proc` start/exit events (`tools/proc_events_check.sh`) | Both builds, both boards: `started` and `exited` for both short processes, process listed while it runs | - |
| I5 | HTTP MCP with SSE open (`tools/mcp_http_sse_check.py`) | Both builds, both boards: POST answered with 1 SSE client (7.7-10.2 ms), SSE 1-4 `200`, SSE 5 `503`, 1 server thread after close | - |
| I6 | NPU probe, 050b on ventuno-two (`tools/npu_probe_check.sh`, 270M Q8_0 on HTP0, 3 completions, 95 s) | llama-server found by `engine_slots`; slot state `generating_tokens` on 2 ticks (the third request fell between ticks); GLINK 12-78 IRQ/s around the requests, 0 otherwise; VRAM 238-257 MB estimate as user, 370 MB DMA-BUF as root; power +1.3 to +1.7 W while generating; NPU 36-40 C; decode 77-79 tok/s | - |
| I7 | Cost A/B, `bench.py --quick`, ventuno-one 0.4.1 first, ventuno-two 0.5.0 first | Stream 1000: 12.98/12.92 -> 12.80/12.83 ms CPU per tick. Stream 200: 2.68/2.65 -> 2.62/2.58 % of one core. `--proc` stream: 30.4/30.7 -> 30.5/29.6 ms per tick. TUI: 5.81/5.75 -> 5.53/5.78 %. One-shot `--json`: 131/149 -> 116/114 ms CPU. MCP diagnostics median 27.3/18.6 -> 17.5/19.7 ms. Stream RSS at tick 5: 2.8 -> 3.1 MB, fds 78-81 unchanged | no change |
| I8 | Leak soak 8 min, 050 on ventuno-one (`tools/soak.py`: stream 500 `--proc --summary`, MCP stdio, TUI, PID churn) | MCP: RSS 3.37-3.38 MB flat, 79 fds. TUI: 4.90 MB flat, 893-895 fds. **Stream with `--summary`: +111 kB/min** (3.43 -> 4.10 MB in 6 min), 0.4.1 grew +20 kB/min. Cause: edgetop-core's `SummaryAccumulator` kept a full clone of each sample, with one `String` per temperature zone, for the phase report. Without `--summary` nothing is kept | fixed in edgetop-core 0.2.1, see I9 |
| I9 | Leak soak 3 min, 050c (edgetop-core 0.2.1) on ventuno-one | MCP 3.37-3.40 MB, TUI 4.92 MB, fds flat (83/79/890-893). Stream with `--summary`: +80 then +120 kB/min, too short to tell from 050 (RSS grows in page steps). By size: a stored sample was 288 B (`size_of::<SummarySample>()`) plus about 0.5 kB of strings; 0.2.1 leaves the strings out, so about 0.4 kB per tick remains (estimate), still above 0.4.1 | follow-up: store a compact phase record (the report reads about 12 numeric fields), then a 30 min soak |

## Follow-up (not blocking)

- edgetop-core: `SummaryAccumulator.samples` should keep only what the phase report reads (a
  small `Copy` record) instead of a 288 B `SummarySample` per tick. Measure with a 30 min soak.

- edgetop-core: let a platform give its own MCP tool descriptions (ventop-ai 0.4.1 named the
  Action Brain, power/fan, and the `include_raw_thermals` default).
