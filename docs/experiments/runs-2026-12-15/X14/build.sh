set -e
source $HOME/.cargo/env 2>/dev/null
S=/mnt/d/tmp/claude/s/627800252539/scratchpad
export CARGO_TARGET_DIR=$HOME/tgt-x14
cd $S/x14/ventop-ai
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -2
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
sha256sum $B; ls -l $B
cp $B $S/x14/ventop-ai-$1
