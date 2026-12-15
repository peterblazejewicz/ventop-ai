#!/bin/bash
# DRM discovery parity: base and candidate stream side by side (35 s); glxgears (Xwayland) runs
# from t=12 s for 8 s. usage: drm_pair.sh <tag>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X06; tag=$1
export DISPLAY=:0 XAUTHORITY=$(ls /run/user/1000/.mutter-Xwaylandauth.* | head -1)
pgrep -a Xwayland > $R/D_${tag}_client.txt
bin/ventop-ai-x06base --stream 1000 --duration 35 > $R/D_${tag}_x06base.ndjson 2>/dev/null &
A=$!
bin/ventop-ai-x06 --stream 1000 --duration 35 > $R/D_${tag}_x06.ndjson 2>/dev/null &
B=$!
sleep 12
echo "client_start_ms $(date +%s%3N)" >> $R/D_${tag}_client.txt
timeout 8 glxgears >> $R/D_${tag}_client.txt 2>&1 &
C=$!
wait $C
echo "client_end_ms $(date +%s%3N)" >> $R/D_${tag}_client.txt
wait $A $B
pgrep -a Xwayland >> $R/D_${tag}_client.txt
