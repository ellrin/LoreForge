#!/bin/sh
# Replays seats of a recorded meeting on the real LOCAL model (no cloud call is started).
#   scripts/e2e/replay/run.sh cases.json
# `cases.json`: see replay.rs. `data` in it must be a COPY of the recorded data folder.
# LOREFORGE_HOME (the folder with private/shared: the profile and the local model's choice) is
# found from git's common dir when this is a worktree, else the repo root.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/../../.." && pwd)"
cd "$app"
common="$(git rev-parse --path-format=absolute --git-common-dir)"
export LOREFORGE_NO_KEYCHAIN=1
export LOREFORGE_HOME="${LOREFORGE_HOME:-$(dirname "$common")}"
export LC_REPLAY_CASES="$1"
# the local model is the only engine used here: a `claude` that always fails is put first on PATH, so
# that a call that fell back to the cloud would stop instead of being made
stub="$(mktemp -d)"
printf '#!/bin/sh\necho "replay: no cloud call" >&2\nexit 1\n' > "$stub/claude"
chmod +x "$stub/claude"
export PATH="$stub:$PATH"
cargo test -p lc-server replay_a_seat -- --ignored --nocapture --test-threads=1
