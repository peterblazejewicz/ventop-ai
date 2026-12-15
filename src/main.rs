// SPDX-License-Identifier: BSD-3-Clause AND MIT
// Portions Copyright (c) 2025 Alex Jokela and contributors (BSD-3-Clause)
// Portions Copyright (c) 2026 Piotr Błażejewicz and contributors (MIT)

use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use sysinfo::System;

use edgetop_core::cli::{parse_args, run_cli_mode, CliAction, CliOptions};
use edgetop_core::stream::{run_stream, StreamOptions};
use edgetop_core::EdgePlatform;

use ventop_ai::action_brain::*;
use ventop_ai::hardware::*;
use ventop_ai::hexagon::*;
use ventop_ai::platform::{VentunoPlatform, METADATA};
use ventop_ai::sysinfo_ext::{get_top_processes, ProcessSortMode};
use ventop_ai::ui::{render_ui, UiState};

fn print_help() {
    println!(
        "ventop-ai {} - Arduino Ventuno Q Dual-Brain & Hexagon NPU System Monitor",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("USAGE:");
    println!("    ventop-ai [OPTIONS]");
    println!();
    println!("OPTIONS:");
    println!(
        "    -j, --json               Output a single JSON telemetry snapshot to stdout and exit"
    );
    println!("    -1, --oneshot            Output a single plaintext telemetry snapshot to stdout and exit");
    println!("    -s, --stream [MS]        Stream continuous NDJSON snapshots at interval in ms (default: 200ms)");
    println!("    -w, --watch [SECS]       Stream continuous NDJSON snapshots at interval in seconds (default: 1s)");
    println!("    -d, --duration <SECS>    Run streaming session for specified duration in seconds and exit");
    println!(
        "    --summary                Print run summary report (min/median/p90/max) at stream exit"
    );
    println!("    --active-threshold-pct <PCT> CPU threshold % for tracked process co-activity (default: 50.0)");
    println!("    --calibrate-idle         Calibrate board idle power baseline at startup from live sensor");
    println!("    --idle-baseline-w <W>    Override board idle power baseline in Watts (default: 11.3 W)");
    println!("    --mark-file <PATH>       Inject phase event markers from file into top-level .marker field");
    println!(
        "    --mcp                    Run headless Model Context Protocol (MCP) JSON-RPC 2.0 server over stdio"
    );
    println!(
        "    --mcp-port <PORT>        Run headless MCP HTTP + SSE streaming server on 0.0.0.0:<PORT>"
    );
    println!(
        "    --mcp-listen <ADDR:PORT> Run headless MCP HTTP + SSE streaming server on <ADDR:PORT>"
    );
    println!(
        "    --schema                 Print comprehensive JSON schema & field dictionary and exit"
    );
    println!("    -p, --proc <names>       Track specific processes & thread-to-core placement (comma-separated)");
    println!("    -t, --threads            Include thread-level placement detail in JSON stream");
    println!("    -v, --version            Print version information and exit");
    println!("    -h, --help               Print this help message and exit");
    println!();
    println!("INTERACTIVE TUI CONTROLS:");
    println!("    q, Q, Esc        Quit");
    println!("    ▲ / ▼ or j / k   Scroll process table");
    println!("    PgUp / PgDn      Scroll process table by 10 rows");
    println!("    Home / g         Jump to top of process table");
    println!("    c / m / p / n    Sort processes by CPU / Memory / PID / Name");
    println!("    /                Filter processes by name");
    println!();
    println!("STREAMING, MCP & SCRIPTING EXAMPLES:");
    println!("    ./ventop-ai --json | jq .hexagon_npu");
    println!("    ./ventop-ai --stream 200 --proc llama-server,arduino-router");
    println!("    ./ventop-ai --stream 500 --duration 60 --summary --proc llama-server");
    println!("    ./ventop-ai --mcp");
    println!("    ./ventop-ai --mcp-port 8765 --stream 500");
    println!("    ./ventop-ai --schema");
    println!("    ./ventop-ai --oneshot --proc llama");
    println!();
    println!("NOTES:");
    println!("    * Real-time Hexagon NPU monitoring tracks FastRPC sessions, DMA-BUF VRAM, and GLINK mailbox rates.");
    println!("    * Dual-Brain architecture monitors both the AI Brain (QCS8275) and the Action Brain (STM32H5).");
    println!("    * Thread placement maps threads to Big (Gold/Prime A78C) vs Little (Silver A55) CPU clusters.");
    println!("    * Event markers (--mark-file) are injected directly into the snapshot's top-level .marker field, while process starts/exits appear in .events[].");
}

/// Set by SIGINT/SIGTERM: the stream loop stops and `--summary` is still printed.
static TERMINATING: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn sig_handler(_: libc::c_int) {
    TERMINATING.store(true, Ordering::SeqCst);
}

fn main() -> Result<()> {
    // Install panic hook to restore terminal
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        let msg = panic_info.to_string();
        if !msg.contains("Broken pipe") {
            default_hook(panic_info);
        }
    }));

    let args: Vec<String> = std::env::args().collect();
    let action = match parse_args(args.iter(), &METADATA) {
        Ok(action) => action,
        Err(err) => {
            eprintln!("{}", err);
            eprintln!("For more information, try '--help'");
            std::process::exit(2);
        }
    };
    // The HTTP MCP SSE stream ticks every second unless --stream/--watch sets an interval.
    let explicit_interval = args
        .iter()
        .skip(1)
        .any(|a| matches!(a.as_str(), "-s" | "--stream" | "-w" | "--watch"));

    match action {
        CliAction::PrintHelp => {
            print_help();
            Ok(())
        }
        CliAction::Stream(opts) => run_stream_mode(opts),
        CliAction::RunTui(opts) => {
            let mut platform = VentunoPlatform::new(Vec::new(), false);
            if opts.calibrate_idle {
                platform.calibrate_idle_baseline();
            } else if let Some(w) = opts.idle_baseline_w {
                platform.set_idle_baseline_w(w);
            }
            run_tui()
        }
        CliAction::Json(ref opts) | CliAction::Oneshot(ref opts) => {
            let mut platform =
                VentunoPlatform::new(opts.tracked_processes.clone(), opts.include_threads)
                    .with_oneshot_window();
            run_cli_mode(&mut platform, action)?;
            Ok(())
        }
        CliAction::McpHttp(addr, mut opts) => {
            if !explicit_interval {
                opts.interval_ms = 1000;
            }
            let mut platform =
                VentunoPlatform::new(opts.tracked_processes.clone(), opts.include_threads);
            run_cli_mode(&mut platform, CliAction::McpHttp(addr, opts))?;
            Ok(())
        }
        other => {
            let opts = match &other {
                CliAction::McpStdio(o) => (o.tracked_processes.clone(), o.include_threads),
                _ => (Vec::new(), false),
            };
            let mut platform = VentunoPlatform::new(opts.0, opts.1);
            run_cli_mode(&mut platform, other)?;
            Ok(())
        }
    }
}

/// NDJSON stream (`--stream`, `--watch`, `--summary`, `--duration`, `--mark-file`).
///
/// Runs edgetop-core's stream loop with a SIGINT/SIGTERM flag, so Ctrl-C ends the run and the
/// `--summary` report is still printed.
fn run_stream_mode(opts: CliOptions) -> Result<()> {
    TERMINATING.store(false, Ordering::SeqCst);
    #[cfg(unix)]
    // SAFETY: Registering a C-ABI signal handler for SIGINT and SIGTERM.
    // The signal handler `sig_handler` only performs an atomic store (SeqCst)
    // to static `TERMINATING`, which is strictly async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, sig_handler as *const () as libc::sighandler_t);
        libc::signal(
            libc::SIGTERM,
            sig_handler as *const () as libc::sighandler_t,
        );
    }

    let mut platform = VentunoPlatform::new(opts.tracked_processes.clone(), opts.include_threads);
    if opts.calibrate_idle {
        platform.calibrate_idle_baseline();
    } else if let Some(w) = opts.idle_baseline_w {
        platform.set_idle_baseline_w(w);
    }
    let stream_opts = StreamOptions {
        interval_ms: opts.interval_ms,
        tracked_patterns: opts.tracked_processes.clone(),
        include_threads: opts.include_threads,
        duration_secs: opts.duration_secs,
        summary: opts.summary,
        mark_file: opts.mark_file.clone(),
        active_threshold_pct: opts.active_threshold_pct,
    };
    let start = Instant::now();
    let stdout = io::stdout();
    let accumulator = run_stream(&mut platform, &stream_opts, stdout.lock(), || {
        TERMINATING.load(Ordering::SeqCst)
    });
    if opts.summary {
        print!(
            "{}",
            accumulator.format_report(
                platform.metadata(),
                opts.active_threshold_pct,
                start.elapsed().as_secs_f64(),
            )
        );
    }
    Ok(())
}

fn run_tui() -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // The process table leaves threads out (get_top_processes), so sysinfo need not read them.
    let proc_refresh = sysinfo::ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_memory()
        .with_user(sysinfo::UpdateKind::OnlyIfNotSet)
        .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet);
    let mut sys = System::new_with_specifics(
        sysinfo::RefreshKind::nothing()
            .with_cpu(sysinfo::CpuRefreshKind::nothing().with_cpu_usage())
            .with_memory(sysinfo::MemoryRefreshKind::everything())
            .with_processes(proc_refresh),
    );

    let mut ui_state = UiState::default();
    let tick_rate = Duration::from_millis(1000);
    let mut last_tick = Instant::now();

    let per_core_pct: Vec<f32> = sys.cpus().iter().map(|c| c.cpu_usage()).collect();
    let mut clusters = get_cpu_clusters_with_load(&per_core_pct);
    let mut cpu_freqs: Vec<u32> = clusters
        .iter()
        .flat_map(|c| c.cores.iter().map(move |_| c.cur_freq_mhz))
        .collect();
    if cpu_freqs.is_empty() {
        cpu_freqs = get_cpu_frequencies();
    }
    let mut gpu = get_adreno_gpu_metrics();
    let mut power_fan = get_hardware_power_fan();
    let mut thermals = get_consolidated_thermals();
    let mut hexagon = collect_hexagon_snapshot_with_inputs(
        power_fan.board_power_watts,
        Some(nsp_silicon_thermals_from_raw(&thermals.raw_zones)),
    );
    let mut action_brain = collect_action_brain_snapshot();
    let mut mem_transfers = get_memory_transfer_metrics();
    let mut storage = get_storage_snapshot();
    let mut network = get_network_snapshot();
    let mut top_processes = get_top_processes(&sys, 40, ui_state.process_sort);

    loop {
        let uptime = System::uptime();

        terminal.draw(|f| {
            render_ui(
                f,
                &sys,
                &ui_state,
                &clusters,
                &cpu_freqs,
                &gpu,
                &hexagon,
                &action_brain,
                &thermals,
                &power_fan,
                &mem_transfers,
                &storage,
                &network,
                &top_processes,
                uptime,
            );
        })?;

        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_millis(0));

        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    if ui_state.filter_mode {
                        match key.code {
                            KeyCode::Esc | KeyCode::Enter => {
                                ui_state.filter_mode = false;
                            }
                            KeyCode::Backspace => {
                                ui_state.process_filter.pop();
                                ui_state.scroll_offset = 0;
                            }
                            KeyCode::Char(c) => {
                                ui_state.process_filter.push(c);
                                ui_state.scroll_offset = 0;
                            }
                            _ => {}
                        }
                    } else {
                        match key.code {
                            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => {
                                break;
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                let matching_count = top_processes
                                    .iter()
                                    .filter(|p| {
                                        ui_state.process_filter.is_empty()
                                            || p.name
                                                .to_lowercase()
                                                .contains(&ui_state.process_filter.to_lowercase())
                                    })
                                    .count();
                                if ui_state.scroll_offset + 1 < matching_count {
                                    ui_state.scroll_offset += 1;
                                }
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                ui_state.scroll_offset = ui_state.scroll_offset.saturating_sub(1);
                            }
                            KeyCode::PageDown => {
                                let matching_count = top_processes
                                    .iter()
                                    .filter(|p| {
                                        ui_state.process_filter.is_empty()
                                            || p.name
                                                .to_lowercase()
                                                .contains(&ui_state.process_filter.to_lowercase())
                                    })
                                    .count();
                                ui_state.scroll_offset = (ui_state.scroll_offset + 10)
                                    .min(matching_count.saturating_sub(1));
                            }
                            KeyCode::PageUp => {
                                ui_state.scroll_offset = ui_state.scroll_offset.saturating_sub(10);
                            }
                            KeyCode::Home | KeyCode::Char('g') => {
                                ui_state.scroll_offset = 0;
                            }
                            KeyCode::Char('c') => {
                                ui_state.process_sort = ProcessSortMode::CpuDesc;
                                ui_state.scroll_offset = 0;
                                top_processes = get_top_processes(&sys, 40, ui_state.process_sort);
                            }
                            KeyCode::Char('m') => {
                                ui_state.process_sort = ProcessSortMode::MemoryDesc;
                                ui_state.scroll_offset = 0;
                                top_processes = get_top_processes(&sys, 40, ui_state.process_sort);
                            }
                            KeyCode::Char('p') => {
                                ui_state.process_sort = ProcessSortMode::PidAsc;
                                ui_state.scroll_offset = 0;
                                top_processes = get_top_processes(&sys, 40, ui_state.process_sort);
                            }
                            KeyCode::Char('n') => {
                                ui_state.process_sort = ProcessSortMode::NameAsc;
                                ui_state.scroll_offset = 0;
                                top_processes = get_top_processes(&sys, 40, ui_state.process_sort);
                            }
                            KeyCode::Char('/') => {
                                ui_state.filter_mode = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if last_tick.elapsed() >= tick_rate {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, proc_refresh);

            let per_core_pct: Vec<f32> = sys.cpus().iter().map(|c| c.cpu_usage()).collect();
            clusters = get_cpu_clusters_with_load(&per_core_pct);
            cpu_freqs = clusters
                .iter()
                .flat_map(|c| c.cores.iter().map(move |_| c.cur_freq_mhz))
                .collect();
            if cpu_freqs.is_empty() {
                cpu_freqs = get_cpu_frequencies();
            }
            gpu = get_adreno_gpu_metrics();
            power_fan = get_hardware_power_fan();
            thermals = get_consolidated_thermals();
            hexagon = collect_hexagon_snapshot_with_inputs(
                power_fan.board_power_watts,
                Some(nsp_silicon_thermals_from_raw(&thermals.raw_zones)),
            );
            action_brain = collect_action_brain_snapshot();
            mem_transfers = get_memory_transfer_metrics();
            storage = get_storage_snapshot();
            network = get_network_snapshot();
            top_processes = get_top_processes(&sys, 40, ui_state.process_sort);

            last_tick = Instant::now();
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    Ok(())
}
