set -e
source $HOME/.cargo/env 2>/dev/null
S=/mnt/d/tmp/claude/s/627800252539/scratchpad
export CARGO_TARGET_DIR=$HOME/tgt-x34
cd $S/x34/ventop-ai
echo "ventop-ai $(git rev-parse --short HEAD) edgetop-core $(git -C ../edgetop-core rev-parse --short HEAD)"
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -2
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
sha256sum $B; ls -l $B
cp $B $S/x34/ventop-ai-$1
