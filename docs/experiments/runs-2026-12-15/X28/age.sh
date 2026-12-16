#!/bin/bash
# Per-zone age runs under strace (hook off), cpu2. Arg: stream|mcp, order
cd ~/develop/ventop-ai/exp-2026-12-15; R=runs/X28; m=$1; shift
for b in "$@"; do
  echo "$(date +%T) age $m $b"
  if [ $m = stream ]; then
    timeout 80 strace -f -ttt -yy --seccomp-bpf -e trace=pread64,write -o $R/A_stream_$b.strace \
      taskset -c 2 bin/ventop-ai-$b --stream 1000 --duration 60 > /dev/null 2>&1
  else
    X28_STRACE=$R/A_mcp_$b.strace timeout 120 python3 $R/x28mcp.py bin/ventop-ai-$b 2 diag $R/A_mcp_$b
  fi
  sleep 2
done; echo "$(date +%T) done"; pgrep -af "ventop-ai-(s1|x28)|strace" || true
