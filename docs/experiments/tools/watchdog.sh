#!/usr/bin/env bash
# Host-side watchdog for the Ventuno Q optimization session (2026-12-15 -> 2026-12-16 10:03 CEST).
# Read-only sampling of both boards: one ssh per board per sample, /proc and /sys only.
#
# Usage: watchdog.sh loop <minutes>
#   Samples every 60 s for up to <minutes>, appends one line per sample to the run log,
#   and exits early printing lines that start with ALERT when a rule fires.
#   Prints "CLEAN <last sample>" when the window ends without an alert.
#
# Alert rules:
#   - CPU, GPU or MEM >= 85 % on 3 consecutive samples (NPU: no cheap source, reported n/a)
#   - experiment process (args contain exp-2026-12-15) with elapsed > 900 s (alert once per pid)
#   - experiment process with elapsed > 1800 s: killed (TERM, then KILL after 10 s), reported
#   - max thermal zone >= 85 C (WARN at >= 80 C is logged only)
#   - board unreachable on 3 consecutive samples
#   - current time >= 2026-12-16 10:03 CEST (ALERT DEADLINE)
set -u

DIR="$(cd "$(dirname "$0")" && pwd)"
RUN_DIR="$DIR/../runs-2026-12-15"
LOG="$RUN_DIR/watchdog.log"
STATE="$DIR/watchdog.state"
mkdir -p "$RUN_DIR"
DEADLINE_EPOCH=$(date -d '2026-12-16 10:03 +0100' +%s)
EXP_PATTERN='exp-2026-12-15'
SSH_OPTS='-o ConnectTimeout=5 -o BatchMode=yes'

NAMES=(one two)
HOSTS=(ventuno-one ventuno-two)

# Read-only snippet, piped to "sh -s" on the board (keeps the pattern out of the remote argv).
REMOTE_SNIP=$(cat <<'EOF'
cpu_read() { awk '/^cpu /{t=0; for(i=2;i<=NF;i++) t+=$i; print t, $5+$6}' /proc/stat; }
set -- $(cpu_read); T1=$1; I1=$2
G1=$(cat /sys/class/devfreq/3d00000.gpu/power/runtime_active_time 2>/dev/null)
U1=$(cut -d' ' -f1 /proc/uptime)
sleep 1
set -- $(cpu_read); T2=$1; I2=$2
G2=$(cat /sys/class/devfreq/3d00000.gpu/power/runtime_active_time 2>/dev/null)
U2=$(cut -d' ' -f1 /proc/uptime)
MT=$(awk '/^MemTotal:/{print $2}' /proc/meminfo)
MA=$(awk '/^MemAvailable:/{print $2}' /proc/meminfo)
awk -v t1="$T1" -v t2="$T2" -v i1="$I1" -v i2="$I2" -v g1="$G1" -v g2="$G2" \
    -v u1="$U1" -v u2="$U2" -v mt="$MT" -v ma="$MA" 'BEGIN{
  dt=t2-t1; di=i2-i1
  cpu = (dt>0) ? sprintf("%.0f", 100*(dt-di)/dt) : "n/a"
  mem = (mt>0) ? sprintf("%.0f", 100*(mt-ma)/mt) : "n/a"
  wall=(u2-u1)*1000
  gpu = (g1!="" && g2!="" && wall>0) ? sprintf("%.0f", 100*(g2-g1)/wall) : "n/a"
  if (gpu!="n/a" && gpu+0>100) gpu=100
  if (gpu!="n/a" && gpu+0<0) gpu=0
  print "cpu", cpu
  print "mem", mem
  print "gpu", gpu
  print "npu n/a"
}'
for z in /sys/class/thermal/thermal_zone*; do
  echo "$(cat $z/temp 2>/dev/null) $(cat $z/type 2>/dev/null)"
done | awk 'NF>=2 && $1+0>0 { if(!n || $1+0>m){m=$1+0; ty=$2}; n=1 }
  END { if(n) printf "tmax %.1f %s\n", m/1000, ty; else print "tmax n/a n/a" }'
ps -eo pid,etime,pcpu,args 2>/dev/null | grep "exp-2026-12-15" | grep -v grep | \
  awk '{ e=$2; d=0; if (index(e,"-")) { split(e,x,"-"); d=x[1]; e=x[2] }
         n=split(e,p,":"); s=0; for(i=1;i<=n;i++) s=s*60+p[i]; s+=d*86400
         a=""; for(i=4;i<=NF;i++) a=a" "$i
         print "P", $1, s, $3, a }'
echo END
EOF
)

# ---- state (streaks and alert flags survive between calls) ----
st_get() { [ -f "$STATE" ] && awk -v k="$1" '$1==k{v=$2} END{print v+0}' "$STATE" || echo 0; }
st_set() {
  local tmp="$STATE.tmp"
  { [ -f "$STATE" ] && awk -v k="$1" '$1!=k' "$STATE"; echo "$1 $2"; } > "$tmp" && mv -f "$tmp" "$STATE"
}

ALERTS=()
alert() {  # board, rule, detail
  local line="ALERT $1: $2 | $3"
  ALERTS+=("$line")
  echo "$(date '+%Y-%m-%d %H:%M:%S %z') $line" >> "$LOG"
}

sample() {  # name host outfile
  local name=$1 host=$2 out=$3
  if printf '%s\n' "$REMOTE_SNIP" | timeout 25 ssh $SSH_OPTS "$host" 'sh -s' > "$out.raw" 2>/dev/null \
     && grep -q '^END$' "$out.raw"; then
    echo "up" > "$out"; grep -v '^END$' "$out.raw" >> "$out"
  else
    echo "down" > "$out"
  fi
}

kill_pid() {  # name host pid args
  local name=$1 host=$2 pid=$3 args=$4 res
  [[ "$pid" =~ ^[0-9]+$ ]] || return 0
  res=$(timeout 30 ssh $SSH_OPTS "$host" "kill $pid; sleep 10; if kill -0 $pid 2>/dev/null; then kill -9 $pid; echo KILL9_SENT; else echo EXITED_ON_TERM; fi" 2>&1)
  alert "$name" "EXP_KILLED_30MIN" "pid $pid ($args) killed by watchdog: $res"
}

check_board() {  # name outfile  -> prints one fragment line to stdout
  local name=$1 f=$2 host up cpu mem gpu npu tmax ztype nexp pids kv m v
  host=${HOSTS[$([ "$name" = one ] && echo 0 || echo 1)]}
  up=$(head -1 "$f")
  if [ "$up" != "up" ]; then
    local n=$(( $(st_get "${name}_unreach") + 1 ))
    st_set "${name}_unreach" "$n"
    if [ "$n" -ge 3 ] && [ "$(st_get "${name}_unreach_alert")" != 1 ]; then
      alert "$name($host)" "UNREACHABLE" "ssh failed $n samples in a row"
      st_set "${name}_unreach_alert" 1
    fi
    echo "$name=down(${n}x)"
    return 0
  fi
  st_set "${name}_unreach" 0; st_set "${name}_unreach_alert" 0

  cpu=$(awk '$1=="cpu"{print $2}' "$f"); mem=$(awk '$1=="mem"{print $2}' "$f")
  gpu=$(awk '$1=="gpu"{print $2}' "$f"); npu=$(awk '$1=="npu"{print $2}' "$f")
  tmax=$(awk '$1=="tmax"{print $2}' "$f"); ztype=$(awk '$1=="tmax"{print $3}' "$f")

  for kv in "cpu:$cpu" "mem:$mem" "gpu:$gpu"; do
    m=${kv%%:*}; v=${kv#*:}
    if [[ "$v" =~ ^[0-9]+$ ]] && [ "$v" -ge 85 ]; then
      local s=$(( $(st_get "${name}_${m}_streak") + 1 ))
      st_set "${name}_${m}_streak" "$s"
      if [ "$s" -ge 3 ] && [ "$(st_get "${name}_${m}_alert")" != 1 ]; then
        alert "$name($host)" "OVERLOAD $m" "$m ${v}% for $s samples in a row (>=85%)"
        st_set "${name}_${m}_alert" 1
      fi
    else
      st_set "${name}_${m}_streak" 0; st_set "${name}_${m}_alert" 0
    fi
  done

  if [[ "$tmax" =~ ^[0-9.]+$ ]]; then
    if awk -v t="$tmax" 'BEGIN{exit !(t>=85)}'; then
      if [ "$(st_get "${name}_thermal_alert")" != 1 ]; then
        alert "$name($host)" "OVERHEAT" "max thermal ${tmax}C zone $ztype (>=85C)"
        st_set "${name}_thermal_alert" 1
      fi
    else
      st_set "${name}_thermal_alert" 0
    fi
  fi

  nexp=0; pids=""
  while read -r tag pid et pc args; do
    [ "$tag" = "P" ] || continue
    nexp=$((nexp+1)); pids="$pids ${pid}(${et}s)"
    if [ "$et" -gt 1800 ]; then
      kill_pid "$name($host)" "$host" "$pid" "$args"
    elif [ "$et" -gt 900 ] && [ "$(st_get "${name}_pid_${pid}_alert")" != 1 ]; then
      alert "$name($host)" "EXP_RUNTIME" "pid $pid etimes ${et}s (>900s) args:$args"
      st_set "${name}_pid_${pid}_alert" 1
    fi
  done < <(grep '^P ' "$f")

  local warn=""
  if [[ "$tmax" =~ ^[0-9.]+$ ]] && awk -v t="$tmax" 'BEGIN{exit !(t>=80)}'; then warn=" WARN"; fi
  echo "$name=up cpu=${cpu}% mem=${mem}% gpu=${gpu}% npu=${npu} tmax=${tmax}C(${ztype})${warn} exp=${nexp}${pids}"
}

# ---- entry ----
if [ "${1:-}" != "loop" ] || [ -z "${2:-}" ]; then
  echo "usage: watchdog.sh loop <minutes>" >&2; exit 1
fi
MIN=$2
START=$(date +%s); END=$(( START + MIN*60 ))
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
LAST=""

while :; do
  T0=$(date +%s)
  if [ "$T0" -ge "$DEADLINE_EPOCH" ]; then
    alert "all" "DEADLINE" "current time past 2026-12-16 10:03 CEST"
    printf '%s\n' "${ALERTS[@]}"; exit 0
  fi

  for i in 0 1; do
    sample "${NAMES[$i]}" "${HOSTS[$i]}" "$TMP/${NAMES[$i]}" &
  done
  wait

  ALERTS=()
  for i in 0 1; do
    check_board "${NAMES[$i]}" "$TMP/${NAMES[$i]}" > "$TMP/frag_${NAMES[$i]}"
  done
  LINE="$(date '+%Y-%m-%d %H:%M:%S %z') | $(cat "$TMP/frag_one") | $(cat "$TMP/frag_two")"
  echo "$LINE" >> "$LOG"
  LAST="$LINE"

  if [ "${#ALERTS[@]}" -gt 0 ]; then
    printf '%s\n' "${ALERTS[@]}"
    echo "LAST $LINE"
    exit 0
  fi

  if [ $(( T0 + 60 )) -gt "$END" ]; then break; fi
  NOW=$(date +%s); SL=$(( T0 + 60 - NOW ))
  [ "$SL" -gt 0 ] && sleep "$SL"
done

echo "CLEAN $LAST"
