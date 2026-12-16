#!/bin/bash
export CARGO_TARGET_DIR=$HOME/tgt-x28
S=/mnt/d/tmp/claude/s/627800252539/scratchpad/x28
cd $S/ventop-ai
echo "== gates ventop-ai $(git rev-parse --short HEAD) + edgetop-core $(git -C $S/edgetop-core rev-parse --short HEAD)"
cargo fmt --check && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | tail -3
for i in 1 2; do cargo test 2>&1 | grep -E '^test result|FAILED|failed|panicked' | grep -v ' 0 passed' ; done
rustc --version
