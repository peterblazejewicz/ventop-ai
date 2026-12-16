# edgetop-core: dependency and release steps

ventop-ai and mutop-ai both build on the shared library
[edgetop-core](https://github.com/peterblazejewicz/edgetop-core). This page says how the three
repositories fit together and in which order to push and release them.

## How the dependency works

- ventop-ai's `Cargo.toml` has (mutop-ai: `0.2.0`)
  `edgetop-core = { version = "0.3.1", path = "../edgetop-core" }`.
  Cargo builds whatever is in the sibling folder `../edgetop-core`, on whatever branch it is on.
  `version` only checks compatibility: `0.3.1` accepts 0.3.1 and later 0.3.x (not 0.3.0), and rejects `0.2.x` and `0.4.x`.
- On GitHub there is no sibling folder. Each consumer's `.github/workflows/ci.yml` checks out
  edgetop-core at a fixed tag (`ref: v0.3.1` for ventop-ai, `v0.2.0` for mutop-ai until it moves) and moves it to `../edgetop-core` before building:
  ventop-ai in 5 jobs, mutop-ai in 3.
- **So the tag named in CI must exist on GitHub before a consumer's CI can pass.**
- rktop-ai does not use this repository. It has its own copy in `crates/edgetop-core`, labelled
  0.3.0, which is a different code line (see "Later" below).

## State on 2026-12-13 before the first push (historical)

| Repository | Local branch | On top of `main` | GitHub |
| --- | --- | --- | --- |
| edgetop-core | `fix/board-overhead-2026-12-13` | 7 commits, version 0.2.0 | **repository is empty**: no branch, no tag |
| mutop-ai | `chore/edgetop-core-0.2.0` | 3 commits | `main` up to date; CI has failed since 2026-11-08 |
| ventop-ai | `feat/edgetop-core-0.5.0` | 19 commits, version 0.5.0 | local `main` has 1 unpushed commit (`abcb92a`, editorconfig) |

The empty edgetop-core repository is the most likely reason that mutop-ai's CI fails: its jobs check
out a repository with no content.

## Order

1. edgetop-core: push `main`, merge the fix branch, tag `v0.2.0`, push the tag.
2. mutop-ai: merge `chore/edgetop-core-0.2.0`.
3. ventop-ai: wait for the board run of 0.5.0 and its CHANGELOG entry, then merge and tag `v0.5.0`.

Steps 2 and 3 need only step 1. They do not depend on each other.

## 1. edgetop-core 0.2.0

The repository is empty, so there is no base branch for a pull request yet. Choose one way.

**A. Direct (no review on GitHub):**

```powershell
cd D:\develop\edgetop-core
git switch main
git merge --ff-only fix/board-overhead-2026-12-13
git tag -a v0.2.0 -m "edgetop-core 0.2.0"
git push -u origin main
git push origin v0.1.0 v0.2.0
```

**B. With a pull request:**

```powershell
cd D:\develop\edgetop-core
git push -u origin main                      # 0.1.2 becomes the base
git push origin v0.1.0
git push -u origin fix/board-overhead-2026-12-13
gh pr create --base main --head fix/board-overhead-2026-12-13 --title "edgetop-core 0.2.0: board overhead fixes"
# after CI is green, merge it ("Rebase and merge" keeps the commits), then:
git switch main
git pull --ff-only
git tag -a v0.2.0 -m "edgetop-core 0.2.0"     # tag the commit that is on main now
git push origin v0.2.0
```

Make the tag **after** the merge, on `main`. If you squash or make a merge commit, the branch
commit is not on `main`, and a tag made before the merge points at the wrong commit.

Check: the edgetop-core CI is green (format, clippy, tests on Ubuntu and Windows). The branch passes
all of them locally, and it formats `src/thermal_view.rs`, which failed `cargo fmt --check` on `main`.

What 0.2.0 contains (from the commits):

- procfs files are read to EOF (the GLINK interrupt rate was always 0);
- MCP SSE streams on their own threads (at most 4, then HTTP 503); compact tool JSON;
- `EdgePlatform::attach_events`: process start/exit events go into the stream output;
- `EdgePlatform::mcp_diagnostics_payload` and `mcp_snapshot_payload`, with defaults that keep the
  0.1 behaviour;
- **breaking**: `Snapshot` needs only `Serialize` (it needed `Deserialize` too). Under semver a 0.x
  breaking change goes to the next minor number, so 0.2.0.

## 2. mutop-ai

```powershell
cd D:\develop\mutop-ai
git push -u origin chore/edgetop-core-0.2.0
gh pr create --base main --head chore/edgetop-core-0.2.0 --title "Build on edgetop-core 0.2.0"
```

The branch requires 0.2.0 in `Cargo.toml`, checks out `v0.2.0` in CI, and changes one test to
parse the MCP JSON (0.2.0 sends compact JSON). mutop-ai's behaviour changes only where the library
changed: lifecycle events now reach its `--stream` output, and MCP answers are compact JSON.
A version bump of mutop-ai is your choice.

## 3. ventop-ai 0.5.0 (direct pushes, no pull requests)

ventop-ai takes direct pushes to `main`; pull requests are not used. CI runs on pushes to `main` and
on `v*` tags, and it can be started by hand on any branch (`workflow_dispatch`). So run CI on the
branch first, and move `main` only when it is green. A `v*` tag also publishes a GitHub Release.

```powershell
cd D:\develop\ventop-ai
git switch feat/edgetop-core-0.5.0
git status --short                                   # expect no output
git push origin feat/edgetop-core-0.5.0              # update the branch on GitHub

# 1. CI on the branch, before main moves
gh workflow run ci.yml --ref feat/edgetop-core-0.5.0
gh run list --workflow ci.yml --branch feat/edgetop-core-0.5.0 -L 1   # wait a few seconds for the run to appear
gh run watch --exit-status (gh run list --workflow ci.yml --branch feat/edgetop-core-0.5.0 -L 1 --json databaseId -q '.[0].databaseId')
#    expect: formatting, clippy, tests, aarch64 build, security audit green; "Publish GitHub Release" skipped

# 2. Fast-forward main to the branch and push it
git switch main
git pull --ff-only
git merge --ff-only feat/edgetop-core-0.5.0          # refuses if main moved; then stop and ask
git push origin main
gh run watch --exit-status (gh run list --workflow ci.yml --branch main -L 1 --json databaseId -q '.[0].databaseId')

# 3. Tag the release (this publishes the GitHub Release with the aarch64 package)
Select-String -Path Cargo.toml -Pattern '^version'   # expect 0.5.0
git tag -a v0.5.0 -m "ventop-ai 0.5.0"
git push origin v0.5.0
gh run watch --exit-status (gh run list --workflow ci.yml --branch v0.5.0 -L 1 --json databaseId -q '.[0].databaseId')

# 4. Remove the branch
git push origin --delete feat/edgetop-core-0.5.0
git branch -d feat/edgetop-core-0.5.0                # -d works: main contains it
```

The branch also contains the 0.4.1 release commit (`db6d1d1`), which was never tagged. The
CHANGELOG lists 0.4.1 and 0.5.0 separately, so 0.5.0 is the next published release after 0.4.0.
Do not tag `v0.4.1` afterwards: any `v*` tag push starts the release job and publishes a release.

## Later: each new edgetop-core release

1. In edgetop-core: change, test, bump `version` in `Cargo.toml` (0.x: breaking change → next
   minor, otherwise next patch), merge to `main`, tag `vX.Y.Z` on `main`, push the tag.
2. In each consumer, in one commit:
   - `Cargo.toml`: `version = "X.Y.Z"`;
   - `.github/workflows/ci.yml`: every `ref: vX.Y.Z` (search for `ref: v`);
   - `cargo update -p edgetop-core`, then `cargo test` and `cargo clippy --all-targets`.
3. Before you build a consumer's release binary on your machine, put the sibling folder on the tag:
   `git -C ../edgetop-core switch --detach vX.Y.Z`. Otherwise the binary contains whatever branch
   is checked out there, and `version` does not catch a patch-level difference.

rktop-ai's vendored copy (`crates/edgetop-core`) is also labelled 0.3.0, but it is a separate code
line: edgetop-core 0.3.0 here (compact `--summary` records) is a different library. Before rktop-ai
moves to this repository, compare the two and relabel its copy.

If the sibling folder and the CI checkout become a burden, two alternatives remove them: a git
dependency (`edgetop-core = { git = "https://github.com/peterblazejewicz/edgetop-core", tag = "v0.2.0" }`,
with a local `[patch]` override when you change both repositories at once), or publishing
edgetop-core to crates.io. Neither is needed now.
