#!/bin/bash
# Back up private/: one repository there, or each repository under it.
# Secret scan, commit, pull --rebase, push. Never forces.
#
#   scripts/sync.sh            sync
#   scripts/sync.sh --status   show only
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
. "$(dirname "$0")/lib/private.sh"

status_only=0
case ${1:-} in
  "") ;;
  --status) status_only=1 ;;
  -h|--help) sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "unknown option: $1" >&2; exit 2 ;;
esac

usable git || { echo "git is missing (scripts/setup.sh --check)" >&2; exit 1; }
repos=$(private_repos)
[ -n "$repos" ] || { echo "No repository in private/. Run scripts/setup.sh."; exit 0; }

failed=0
line() { printf '%-18s %s\n' "$label" "$1"; }
fail() { line "$1"; failed=1; }
g() { git -C "$repo" -c core.quotePath=false "$@"; }

conflict() {
  local files
  files=$(g diff --name-only --diff-filter=U | tr '\n' ' ')
  g rebase --abort >/dev/null 2>&1 || true
  if [ -n "$files" ]; then line "CONFLICT in ${files}- your commits are kept here. Resolve: git -C \"${repo}\" pull --rebase"
  else line "pull --rebase failed: git -C \"${repo}\" pull --rebase"; fi
  echo "Stopped."
  exit 1
}

# A stash put back after a pull can clash and still exit 0: never commit the markers.
unmerged() {
  fail "CONFLICT in $(g diff --name-only --diff-filter=U | tr '\n' ' ')- nothing more committed or pushed. Fix the files, then: git -C \"${repo}\" add <file>"
  echo "Stopped."
  exit 1
}

sync_one() {
  local branch changed remote url upstream hit n other
  if ! is_own_repo "$repo"; then fail "not a usable repository: skipped"; return; fi
  if [ -e "${repo}/.lore-local-only" ]; then line "local only: skipped"; return; fi
  branch=$(g symbolic-ref -q --short HEAD) || { fail "no branch checked out: skipped"; return; }
  for n in rebase-merge rebase-apply MERGE_HEAD CHERRY_PICK_HEAD; do
    other=$(g rev-parse --git-path "$n")
    case $other in /*) ;; *) other="${repo}/${other}" ;; esac
    if [ -e "$other" ]; then fail "unfinished merge or rebase: finish it first"; echo "Stopped."; exit 1; fi
  done
  if [ $status_only = 0 ] && [ -n "$(g ls-files -u)" ]; then unmerged; fi
  changed=$(g status --porcelain --untracked-files=all | grep -c . || true)
  remote=$(g config "branch.${branch}.remote" || true)
  [ -n "$remote" ] || remote=$(g remote | grep -x origin || g remote | head -n1)
  upstream=0
  ! g rev-parse --verify -q '@{u}' >/dev/null 2>&1 || upstream=1

  if [ $status_only = 1 ]; then
    n="${changed} changed"
    if [ -z "$remote" ]; then n="${n}, no remote"
    elif [ $upstream = 1 ]; then n="${n}, $(g rev-list --count '@{u}..HEAD') to push, $(g rev-list --count 'HEAD..@{u}') to pull (at last sync)"
    else n="${n}, never pushed"; fi
    line "$n"
    return
  fi

  if [ "$changed" != 0 ]; then
    g add -A
    # A repository inside this one is synced on its own, never recorded here.
    while IFS= read -r other <&3; do
      case $other in "$repo"/*) g reset -q -- "${other#"$repo"/}" >/dev/null 2>&1 || true ;; esac
    done 3<<<"$repos"
    if ! g diff --cached --quiet; then
      if ! hit=$(scan_staged "$repo"); then
        g reset -q >/dev/null 2>&1 || g rm -r -q --cached . >/dev/null
        fail "REFUSED, looks like a secret (${hit}): nothing committed"
        return
      fi
      n=$(g diff --cached --name-only | grep -c .)
      g commit -q -m "Sync: update ${n} files" || { fail "commit failed"; return; }
      line "committed ${n} files"
    fi
  fi
  g rev-parse --verify -q HEAD >/dev/null || { line "nothing to commit"; return; }
  if [ -z "$remote" ]; then line "no remote: kept on this computer"; return; fi

  url=$(g config "remote.${remote}.url" || true)
  case $(remote_visibility "$url") in
    public) fail "REFUSED, the remote is a PUBLIC repository"; return ;;
    offline) fail "not pushed, cannot tell whether the remote is public: go online (or gh auth login), then run again"; return ;;
  esac
  g fetch -q "$remote" 2>/dev/null || { fail "cannot reach the remote: not pushed"; return; }
  if [ $upstream = 0 ] && g rev-parse --verify -q "refs/remotes/${remote}/${branch}" >/dev/null; then
    g branch -q --set-upstream-to="${remote}/${branch}" "$branch"
    upstream=1
  fi

  # Commits an app already made are scanned too, before they leave.
  if [ $upstream = 1 ]; then set -- '@{u}..HEAD'; else set -- HEAD; fi
  if ! hit=$(g log -p --text --no-ext-diff --no-textconv --no-color -U0 "$1" | scan_patch); then
    fail "REFUSED, a commit looks like it holds a secret (${hit}): not pushed"
    return
  fi

  if [ $upstream = 1 ]; then
    if [ "$(g rev-list --count 'HEAD..@{u}')" != 0 ]; then
      g pull -q --rebase --autostash >/dev/null 2>&1 || conflict
      [ -z "$(g ls-files -u)" ] || unmerged
      line "pulled"
    fi
    [ "$(g rev-list --count '@{u}..HEAD')" != 0 ] || { line "up to date"; return; }
    if g push -q "$remote" "HEAD:$(g config "branch.${branch}.merge")" >/dev/null 2>&1; then line "pushed"
    else fail "push failed: run again, or git -C \"${repo}\" push"; fi
  else
    if g push -q -u "$remote" "$branch" >/dev/null 2>&1; then line "pushed"
    else fail "push failed: git -C \"${repo}\" push"; fi
  fi
}

while IFS= read -r repo <&5; do
  if [ "$repo" = "$private" ]; then label=private; else label=${repo#"$private"/}; fi
  sync_one
done 5<<<"$repos"
exit $failed
