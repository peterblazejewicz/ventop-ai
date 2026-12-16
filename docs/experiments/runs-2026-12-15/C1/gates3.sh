#!/bin/bash
export CARGO_TARGET_DIR=$HOME/tgt-integ
cd /mnt/d/tmp/claude/s/627800252539/scratchpad/integ/ventop-ai
cargo fmt --check && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | tail -2
for i in 1 2 3; do cargo test 2>&1 | grep -E '^test result|FAILED|failed' | grep -v ' 0 passed' ; done
