#!/bin/bash
# usage: gates_build.sh <label> [nogates]  (gates on the x26 worktree, then aarch64 release build)
set -e
S=/mnt/d/tmp/claude/s/627800252539/scratchpad/x26
export CARGO_TARGET_DIR=$HOME/tgt-x26
cd $S/ventop-ai
echo "== ventop-ai $(git rev-parse --short HEAD) core $(git -C ../edgetop-core rev-parse --short HEAD) status: $(git status --porcelain | wc -l) modified"
if [ "$2" != nogates ]; then
cargo fmt --check && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | tail -1
cargo test 2>&1 | grep -E '^test result' | awk '{p+=$4; f+=$6} END {print "tests passed", p, "failed", f}'
fi
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -1
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
mkdir -p $S/bin; cp $B $S/bin/ventop-ai-$1
sha256sum $S/bin/ventop-ai-$1; ls -l $S/bin/ventop-ai-$1
