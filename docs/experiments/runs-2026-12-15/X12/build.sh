#!/bin/bash
set -e
export CARGO_TARGET_DIR=$HOME/tgt-x12
S=/mnt/d/tmp/claude/s/627800252539/scratchpad/x12
cd $S/ventop-ai
git -C $S/edgetop-core status --short
echo "== gates ventop-ai with edgetop-core $(git -C $S/edgetop-core rev-parse --short HEAD), ventop-ai $(git rev-parse --short HEAD)"
cargo fmt --check && echo "fmt ok"
cargo clippy --all-targets -- -D warnings 2>&1 | tail -2
for i in 1 2; do cargo test 2>&1 | grep -E '^test result|FAILED|failed' | grep -v ' 0 passed' ; done
echo "== gates edgetop-core (linux)"
(cd $S/edgetop-core && cargo fmt --check && echo "fmt ok" && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo test 2>&1 | grep -E '^test result|FAILED' | grep -v ' 0 passed')
for c in 82f715c:x12base 9f60c9b:x12 f17a8ea:x12w; do
  git -C $S/edgetop-core checkout -q ${c%%:*}
  cargo build --target aarch64-unknown-linux-gnu --release 2>&1 | tail -1
  B=$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/ventop-ai
  cp $B $S/run/ventop-ai-${c##*:}
  echo "${c##*:} ventop-ai $(git rev-parse --short HEAD) edgetop-core ${c%%:*} $(sha256sum $B | cut -d' ' -f1) $(stat -c %s $B)"
done
git -C $S/edgetop-core checkout -q exp/X12
rustc --version
