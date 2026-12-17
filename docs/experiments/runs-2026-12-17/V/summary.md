## Run 1 (bench.py --quick), ventuno-one / ventuno-two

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

## Run 1 extra detail

| board | version | stream1000 ms/tick | %core | stream200 % | proc ms/tick | proc fds | tui % | tui fds 5s/end | tui rss kB | json cpu ms | json wall ms | oneshot cpu ms | mcp diag med ms | mcp snap med ms | mcp cpu ms | snap bytes | diag bytes | stream1000 bytes/tick |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| ventuno-one | v0.5.1 | 11.82 | 1.18 | 2.4 | 17.19 | 81 | 3.04 | 467/466 | 10296 | 141.2 | 416.3 | 141.6 | 16.74 | 3.03 | 176.1 | 5348 | 820 | 6440 |
| ventuno-one | v0.6.0 | 7.36 | 0.74 | 1.13 | 8.64 | 89 | 2.66 | 476/474 | 10300 | 73.5 | 352.6 | 79.5 | 14.33 | 0.78 | 73.3 | 5333 | 822 | 6431 |
| ventuno-one | v0.7.0 | 6.66 | 0.67 | 1.36 | 8.85 | 91 | 2.78 | 476/475 | 10324 | 89.3 | 380.0 | 43.2 | 11.05 | 0.83 | 81.0 | 6531 | 1101 | 7638 |
| ventuno-two | v0.5.1 | 12.94 | 1.29 | 3.68 | 19.09 | 81 | 3.38 | 473/471 | 10316 | 118.3 | 389.8 | 119.3 | 19.18 | 3.16 | 192.4 | 5352 | 823 | 6442 |
| ventuno-two | v0.6.0 | 6.55 | 0.65 | 1.33 | 9.25 | 89 | 2.64 | 485/483 | 10304 | 112.3 | 388.0 | 114.0 | 11.12 | 0.78 | 108.5 | 5352 | 822 | 6448 |
| ventuno-two | v0.7.0 | 8.68 | 0.87 | 1.41 | 9.72 | 91 | 2.77 | 488/487 | 10304 | 99.0 | 386.4 | 100.9 | 21.48 | 1.09 | 156.1 | 6542 | 1101 | 7677 |

## Run 2 (pinned MCP, ventuno-one, bench.py --quick --only mcp, 10 calls per tool)

| core | version | round | diag med ms | snap med ms | process cpu ms | init ms |
|---|---|---|---:|---:|---:|---:|
| 0 | v0.5.1 | 1 | 14.88 | 2.59 | 140.2 | 1.59 |
| 0 | v0.5.1 | 2 | 13.74 | 2.64 | 144.3 | 0.16 |
| 0 | v0.6.0 | 1 | 7.6 | 0.25 | 65.8 | 1.09 |
| 0 | v0.6.0 | 2 | 7.3 | 0.25 | 63.7 | 0.13 |
| 0 | v0.7.0 | 1 | 8.62 | 0.28 | 70.4 | 0.15 |
| 0 | v0.7.0 | 2 | 7.89 | 0.3 | 71.6 | 0.15 |
| 5 | v0.5.1 | 1 | 43.42 | 10.39 | 465.3 | 2.14 |
| 5 | v0.5.1 | 2 | 38.67 | 10.41 | 467.0 | 1.48 |
| 5 | v0.6.0 | 1 | 22.41 | 0.82 | 191.5 | 1.51 |
| 5 | v0.6.0 | 2 | 25.29 | 0.85 | 191.5 | 2.26 |
| 5 | v0.7.0 | 1 | 27.28 | 0.86 | 203.0 | 1.23 |
| 5 | v0.7.0 | 2 | 28.68 | 0.87 | 203.2 | 2.21 |

| MCP, server time (median) | 0.5.1 (today) | 0.6.0 | 0.7.0 |
|---|---:|---:|---:|
| `get_ai_diagnostics`, big core 0 | 13.7-14.9 ms | 7.3-7.6 ms | 7.9-8.6 ms |
| `get_ai_diagnostics`, little core 5 | 38.7-43.4 ms | 22.4-25.3 ms | 27.3-28.7 ms |
| `get_telemetry_snapshot`, big core 0 | 2.59-2.64 ms | 0.25 ms | 0.28-0.30 ms |
| `get_telemetry_snapshot`, little core 5 | 10.39-10.41 ms | 0.82-0.85 ms | 0.86-0.87 ms |
| MCP process CPU, big core 0 | 140-144 ms | 64-66 ms | 70-72 ms |
| MCP process CPU, little core 5 | 465-467 ms | 192 ms | 203 ms |

## Noise check: ventuno-two, one repeat of --only stream (run 3), primary run 1 value in brackets

| version | stream 1000 ms/tick | stream 200 % | --proc ms/tick | --proc fds |
|---|---:|---:|---:|---:|
| v0.5.1 | 12.8 (12.94) | 2.57 (3.68) | 18.84 (19.09) | 81 |
| v0.6.0 | 7.73 (6.55) | 1.31 (1.33) | 9.65 (9.25) | 89 |
| v0.7.0 | 8.26 (8.68) | 1.36 (1.41) | 9.73 (9.72) | 91 |
