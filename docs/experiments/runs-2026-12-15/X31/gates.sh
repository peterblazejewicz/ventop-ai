set -o pipefail
source $HOME/.cargo/env 2>/dev/null
export CARGO_TARGET_DIR=$HOME/tgt-x31-host
cd /mnt/d/tmp/claude/s/627800252539/scratchpad/x31/ventop-ai
cargo fmt ${FMT:---check} && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | grep -E "^(error|warning)|-->|^\s+\|" | head -60
cargo clippy --all-targets -- -D warnings >/dev/null 2>&1 && echo "clippy ok"
cargo test 2>&1 | grep -E "^test result|FAILED|panicked|^error" | head -30
