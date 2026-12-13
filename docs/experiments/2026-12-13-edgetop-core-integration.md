# 2026-12-13 — ventop-ai 0.5.0 on edgetop-core 0.2.0

Follow-up of `2026-12-13-board-overhead-ledger.md`. Goal: move the board-independent fixes of
ventop-ai 0.4.1 into the shared library edgetop-core, make ventop-ai use the library instead of
its own copies, and measure again on the two Ventuno Q boards.

Branches (local, not pushed):

| Repository | Branch | Commits |
| --- | --- | --- |
| edgetop-core | `fix/board-overhead-2026-12-13` | procfs read to EOF; threaded SSE + compact MCP JSON; `attach_events`; `Snapshot: Serialize` only (0.2.0); MCP payload hooks |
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

## Checks on the boards

| ID | Check | Result |
| --- | --- | --- |
| I1 | Value parity 0.4.1 vs 0.5.0 (`tools/parity.py`, `--proc gnome-shell`) | |
| I2 | MCP answers (`tools/mcp_compare.py`): keys, sizes, latency | |
| I3 | `--summary` report side by side | |
| I4 | `--proc` start/exit events (`tools/proc_events_check.sh`) | |
| I5 | HTTP MCP with SSE open (`tools/mcp_http_sse_check.py`) | |
| I6 | NPU probes (`tools/npu_probe_check.sh`) | |
| I7 | Cost A/B 0.4.1 vs 0.5.0 (`tools/bench.py --quick`, boards swapped) | |
| I8 | Short leak soak (`tools/soak.py`, 10 min) | |
