set -o pipefail
source $HOME/.cargo/env 2>/dev/null
export CARGO_TARGET_DIR=$HOME/tgt-x34t-host
cd ${WT:-/mnt/d/tmp/claude/s/627800252539/scratchpad/x34t/ventop-ai}
echo "build $1"
cargo fmt --check || { echo "fmt FAILED"; exit 1; }
echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | grep -E "^(error|warning)|-->" | head -40
cargo clippy --all-targets -- -D warnings >/dev/null 2>&1 && echo "clippy ok" || echo "clippy FAILED"
for i in $(seq ${RUNS:-1}); do cargo test 2>&1 | grep -E "^test result|FAILED|panicked|^error" | head -30; done
