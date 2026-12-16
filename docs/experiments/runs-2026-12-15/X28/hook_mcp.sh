#!/bin/bash
# Hook-on MCP: 60 diag calls 1 s apart per build, one core. Args: core order
cd ~/develop/ventop-ai/exp-2026-12-15; R=runs/X28; c=$1; shift
for b in "$@"; do
  echo "$(date +%T) hook c$c $b"
  timeout 120 python3 $R/x28mcp.py bin/ventop-ai-$b $c diag $R/H_c${c}_${b}_diag prof; sleep 2
done; echo "$(date +%T) done"; pgrep -af "ventop-ai-(s1|x28)" || true
