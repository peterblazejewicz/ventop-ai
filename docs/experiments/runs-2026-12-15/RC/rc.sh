#!/bin/bash
# RC: 0.6.0 rc smoke on ventuno-one, s6 vs rc, hook off.
# usage: rc.sh version | parity | stream <pass>   (odd pass: s6 first; even pass: rc first)
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/RC; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; a=$2
echo "$(date +%T) start $step $a fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
case $step in
version)
  for x in s6 060rc; do
    echo "--- $x --version"; timeout 10 bin/ventop-ai-$x --version 2>&1
    echo "--- $x initialize serverInfo"
    echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"rc","version":"0"}}}' \
      | timeout 10 bin/ventop-ai-$x --mcp 2>/dev/null \
      | python3 -c 'import sys,json; r=json.loads(sys.stdin.readline()); print(json.dumps(r["result"].get("serverInfo")))'
  done 2>&1 | tee $R/V_version.txt
  timeout 120 python3 tools/mcp_compare.py bin/ventop-ai-s6 bin/ventop-ai-060rc 1 > $R/M_mcp_compare_s6_rc.txt 2>&1
  cat $R/M_mcp_compare_s6_rc.txt ;;
parity)
  timeout 120 python3 tools/parity.py bin/ventop-ai-s6 bin/ventop-ai-060rc 20 --proc gnome-shell > $R/P_parity_s6_rc.txt 2>&1
  cat $R/P_parity_s6_rc.txt ;;
stream)
  if [ $((a % 2)) -eq 1 ]; then order="s6 060rc"; else order="060rc s6"; fi
  for x in $order; do
    echo "$(date +%T) stream p$a $x fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
    timeout 280 python3 tools/bench.py bin/ventop-ai-$x $x --quick --only stream > $R/S_stream_${x}_p$a.jsonl 2>&1
    cat $R/S_stream_${x}_p$a.jsonl
  done ;;
esac
echo "$(date +%T) done $step $a fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
pgrep -fa 'ventop-ai-|llama-server' | grep -v -e pgrep -e rc.sh || echo "clean"
