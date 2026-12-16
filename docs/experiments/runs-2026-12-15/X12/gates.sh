#!/bin/bash
export CARGO_TARGET_DIR=$HOME/tgt-x12
S=/mnt/d/tmp/claude/s/627800252539/scratchpad/x12
cd $S/ventop-ai
echo "== gates ventop-ai"
cargo fmt --check && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | tail -1
for i in 1 2; do cargo test 2>&1 | grep -E '^test result|FAILED|failed' | grep -v ' 0 passed' ; done
echo "== gates edgetop-core (linux)"
cd $S/edgetop-core && cargo fmt --check && echo "fmt ok" && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo test 2>&1 | grep -E '^test result|FAILED' | grep -v ' 0 passed'
rustc --version
