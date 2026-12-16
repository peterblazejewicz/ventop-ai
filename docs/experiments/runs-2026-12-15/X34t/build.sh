# usage: build.sh <label>: build the worktree as checked out (git checkout on the Windows side) for aarch64.
set -e
source $HOME/.cargo/env 2>/dev/null
S=/mnt/d/tmp/claude/s/627800252539/scratchpad
export CARGO_TARGET_DIR=$HOME/tgt-x34t
cd ${WT:-$S/x34t/ventop-ai}

echo "build $1"
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -1
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
sha256sum $B; ls -l $B | awk '{print $5}'
cp $B $S/x34t/ventop-ai-$1
