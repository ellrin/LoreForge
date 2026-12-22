# Shared by setup.sh and sync.sh (bash 3.2). Sourced after `root` is set.

# A caller's git variables (a hook, a wrapper) must not redirect the commands below.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY
export GIT_TERMINAL_PROMPT=0

root=${LOREFORGE_HOME:-$root}
private=${LOREFORGE_PRIVATE:-$root/private}

# Is there a git that can be called? (On a Mac without the Command Line Tools,
# /usr/bin/git and /usr/bin/python3 only open an install window.)
usable() {
  local p
  p=$(command -v "$1" 2>/dev/null) || return 1
  if [ "$(uname -s)" = Darwin ] && [ "${p#/usr/bin/}" != "$p" ]; then
    xcode-select -p >/dev/null 2>&1 || return 1
  fi
}

# Folders under private/ (itself included) that have their own .git, one per line.
private_repos() {
  [ -d "$private" ] || return 0
  find -H "$private" -name .git -prune -print 2>/dev/null | sed 's#/\.git$##' | LC_ALL=C sort
}

# git in exactly this repository; never in one further up (that would be LoreForge).
is_own_repo() {
  local top
  top=$(git -C "$1" rev-parse --show-toplevel 2>/dev/null) || return 1
  [ "$(cd "$top" && pwd -P)" = "$(cd "$1" && pwd -P)" ]
}

# Reads a patch; prints "file: kind" for the first added line that looks like a
# credential and returns 1. Same patterns as lore-gitsync `vcs::secret_like`.
scan_patch() {
  local added kind pattern hit
  added=$(mktemp)
  LC_ALL=C awk '/^\+\+\+ /{f=substr($0,7); next} /^\+/{print f "\t" substr($0,2)}' >"$added"
  while IFS='|' read -r kind pattern <&4; do
    hit=$(LC_ALL=C grep -a -m1 -E -e "$pattern" "$added" | cut -f1) || true
    if [ -n "$hit" ]; then
      rm -f "$added"
      echo "${hit}: ${kind}"
      return 1
    fi
  done 4<<'PATTERNS'
Anthropic API key|sk-ant-[A-Za-z0-9_-]{20}
GitHub token|(ghp_|gho_)[A-Za-z0-9_-]{30}
GitHub token|github_pat_[A-Za-z0-9_-]{20}
AWS access key|AKIA[A-Z0-9]{16}
private key|PRIVATE KEY-----
PATTERNS
  rm -f "$added"
}

# What is staged in repository $1: the patterns, then gitleaks when installed.
scan_staged() {
  git -C "$1" diff --cached --text --no-ext-diff --no-textconv --no-color -U0 | scan_patch || return 1
  if command -v gitleaks >/dev/null 2>&1; then
    (cd "$1" && gitleaks git --staged --redact --no-banner >/dev/null 2>&1) || { echo "gitleaks found a secret"; return 1; }
  fi
}

# owner/repo of a GitHub URL, nothing for anything else.
github_slug() {
  printf '%s\n' "$1" | sed -nE 's#^([a-z+]+://)?([^/@]*@)?(ssh\.)?[Gg]it[Hh]ub\.com(:[0-9]+)?[:/]+([^/]+)/([^/]+)/?$#\5/\6#p' | sed 's/\.git$//'
}

# public | private | unknown (could not be checked) | other (not GitHub)
remote_visibility() {
  local slug v
  slug=$(github_slug "$1")
  [ -n "$slug" ] || { echo other; return; }
  command -v gh >/dev/null 2>&1 || { echo unknown; return; }
  v=$(gh repo view "$slug" --json visibility -q .visibility 2>/dev/null </dev/null) || v=""
  case $v in
    PUBLIC|public) echo public ;;
    PRIVATE|private|INTERNAL|internal) echo private ;;
    *) echo unknown ;;
  esac
}
