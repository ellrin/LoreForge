#!/bin/sh
# Points this repository at scripts/hooks (versioned hooks; overrides a global core.hooksPath
# for this repo only — scripts/hooks/commit-msg still runs the global commit-msg hook).
set -e
# The repository this script is in, wherever it is run from.
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
git -C "$root" config core.hooksPath scripts/hooks
# In a linked worktree .git is a file: there is no old hook to remove there.
[ ! -d "$root/.git" ] || rm -f "$root/.git/hooks/pre-commit"
echo "Enabled LoreForge hooks (private/, private words, large files, secret scan)."
