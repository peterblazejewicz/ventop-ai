#!/bin/bash
set -e
E=/home/arduino/develop/ventop-ai/exp-2026-12-17b
cd $E
for v in v0.5.1 v0.6.0 v0.7.0; do
  (cd $v && sha256sum -c ventop-ai-$v-aarch64-unknown-linux-gnu.tar.gz.sha256 && tar xzf ventop-ai-$v-aarch64-unknown-linux-gnu.tar.gz ventop-ai && echo "$v: $(./ventop-ai --version) sha256 $(sha256sum ventop-ai | cut -c1-16)")
done
chmod +x run1.sh run2.sh
grep -m1 'CPU part' /proc/cpuinfo; awk '/^processor/{p=$3} /CPU part/{print "cpu" p, $4}' /proc/cpuinfo | paste -sd' '
