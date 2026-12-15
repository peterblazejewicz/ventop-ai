cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/x02; B=bin/ventop-ai-x02
export EDGETOP_PROF_EVERY=1
case $1 in
 s1000c2)  taskset -c 2 env EDGETOP_PROF=1 $B --stream 1000 --duration 60 >/dev/null 2>$R/B_stream1000_core2.ndjson;;
 s1000c5)  taskset -c 5 env EDGETOP_PROF=1 $B --stream 1000 --duration 60 >/dev/null 2>$R/B_stream1000_core5.ndjson;;
 proc2)    taskset -c 2 env EDGETOP_PROF=1 $B --stream 1000 --duration 60 --proc gnome-shell >/dev/null 2>$R/B_stream1000_proc_core2.ndjson;;
 mcp_diag) python3 $R/mcpgen.py get_ai_diagnostics 30 | taskset -c $2 env EDGETOP_PROF=$R/B_mcp_diag_core$2.ndjson $B --mcp > $R/B_mcp_diag_core$2.out 2>&1;;
 mcp_snap) python3 $R/mcpgen.py get_telemetry_snapshot 30 | taskset -c $2 env EDGETOP_PROF=$R/B_mcp_snap_core$2.ndjson $B --mcp > $R/B_mcp_snap_core$2.out 2>&1;;
esac
