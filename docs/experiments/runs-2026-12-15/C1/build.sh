set -e
export CARGO_TARGET_DIR=$HOME/tgt-integ
cd /mnt/d/tmp/claude/s/627800252539/scratchpad/integ/ventop-ai
cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -2
B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
sha256sum $B; ls -l $B
cp $B /mnt/d/tmp/claude/s/627800252539/scratchpad/integ/ventop-ai-s1
