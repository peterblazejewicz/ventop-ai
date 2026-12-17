# sourced by run1.sh / run2.sh
E=/home/arduino/develop/ventop-ai/exp-2026-12-17b
H=$(hostname)
mkdir -p $E/runs
cond() {  # one line of conditions
  local fan pwm tmax gs
  fan=$(cat /sys/class/hwmon/hwmon0/fan1_input 2>/dev/null); pwm=$(cat /sys/class/hwmon/hwmon0/pwm1 2>/dev/null)
  tmax=$(cat /sys/class/thermal/thermal_zone*/temp | sort -n | tail -1)
  gs=$(top -b -n2 -d3 -w 200 -p "$(pgrep -x gnome-shell | paste -sd,)" | grep gnome-sh | tail -1 | awk '{print $9}')
  echo "COND $1 utc=$(date -u +%FT%TZ) load=$(cut -d' ' -f1-3 /proc/loadavg) up=$(awk '{printf "%.0f", $1/60}' /proc/uptime)min fan=${fan}rpm pwm=$pwm tmax_mC=$tmax gnome_shell_cpu=$gs% users=$(who | wc -l) mem_avail_kB=$(awk '/MemAvailable/{print $2}' /proc/meminfo)"
}
precheck() {  # wait up to 10 min for: no foreign ventop-ai/llama/fio/stress, load1 < 0.5
  local i others l1
  for i in $(seq 0 20); do
    others=$( { pgrep -ax ventop-ai; pgrep -af llama; pgrep -ax fio; pgrep -af 'stress'; } | grep -v -e pgrep )
    l1=$(cut -d' ' -f1 /proc/loadavg)
    if [ -z "$others" ] && awk -v l=$l1 'BEGIN{exit !(l < 0.5)}'; then echo "PRECHECK ok load1=$l1 wait=$((i*30))s"; return 0; fi
    echo "PRECHECK wait $i load1=$l1 others=[$(echo $others)]"
    [ $i -eq 20 ] && { echo "ABORT precheck failed after 10 min"; return 1; }
    sleep 30
  done
}
