#!/bin/bash
set -e
export CARGO_TARGET_DIR=$HOME/tgt-x28
S=/mnt/d/tmp/claude/s/627800252539/scratchpad/x28
mkdir -p $S/run
cd $S/ventop-ai
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -1
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
cp $B $S/run/ventop-ai-$1
echo "$1 ventop-ai $(git rev-parse --short HEAD) edgetop-core 82f715c $(sha256sum $B | cut -d' ' -f1) $(stat -c %s $B)"
