#!/bin/sh
# cargo test that cannot reach the author's data, keys or models: a throwaway HOME (no private
# settings, no `claude` or `agy` login) and a PATH with the build tools only.
#
#   cd L-Reader && ../scripts/test-offline.sh -p lr-server research
set -eu
real="$HOME"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
tools="${CARGO_HOME:-$real/.cargo}/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
env -u CLAUDE_CONFIG_DIR -u ANTHROPIC_API_KEY -u GEMINI_API_KEY -u OPENAI_API_KEY \
  -u LOREFORGE_HOME -u LOREFORGE_PRIVATE -u LORECHRON_DATA \
  HOME="$tmp" CARGO_HOME="${CARGO_HOME:-$real/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$real/.rustup}" \
  PATH="$tools" CARGO_TERM_COLOR=never cargo test --offline "$@"
