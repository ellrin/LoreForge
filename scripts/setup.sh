#!/bin/bash
# Set up LoreForge on this computer: what is missing, who you are, your private data.
#
#   scripts/setup.sh              asks; Enter skips a question; safe to run again
#   scripts/setup.sh --check      shows the state, changes nothing
#   scripts/setup.sh --yes [--id ID] [--name NAME] [--field TEXT] [--taiwan]
#                    [--remote URL]     no questions
#
# It installs nothing, never overwrites a file, and leaves repositories that are
# already under private/ alone.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
. "$(dirname "$0")/lib/private.sh"

usage() { sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; }

yes=0 check=0 id="" name="" field="" remote="" taiwan=""
while [ $# -gt 0 ]; do
  case $1 in
    --yes) yes=1 ;;
    --check) check=1 ;;
    --taiwan) taiwan=1 ;;
    --id|--name|--field|--remote)
      [ $# -ge 2 ] || { echo "$1 needs a value" >&2; exit 2; }
      case $1 in --id) id=$2 ;; --name) name=$2 ;; --field) field=$2 ;; --remote) remote=$2 ;; esac
      shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

lower() { printf '%s' "$1" | tr '[:upper:]' '[:lower:]'; }
valid_id() { printf '%s' "$1" | LC_ALL=C grep -qE '^[a-z0-9_][a-z0-9_-]{0,39}$'; }
if [ -n "$id" ]; then
  id=$(lower "$id")
  valid_id "$id" || { echo "--id: letters, digits, dash (at most 40)" >&2; exit 2; }
fi

say() { printf '  %-5s %s\n' "$1" "$2"; }
head_() { printf '\n%s\n' "$1"; }
# ask "Question" → $reply ("" with --yes, --check or no more input)
ask() {
  reply="" eof=0
  [ $yes = 0 ] && [ $check = 0 ] || return 0
  printf '  ? %s: ' "$1"
  IFS= read -r reply || eof=1
  [ -t 0 ] || printf '\n'
}
# Runs a status command for at most 30 seconds.
limited() {
  if command -v perl >/dev/null 2>&1; then perl -e 'alarm shift; exec @ARGV or exit 127' 30 "$@" </dev/null
  else "$@" </dev/null; fi
}
# version_ge 1.90.0 1.88
version_ge() {
  awk -v a="$1" -v b="$2" 'BEGIN{split(a,x,".");split(b,y,".");for(i=1;i<=3;i++){if(x[i]+0>y[i]+0)exit 0;if(x[i]+0<y[i]+0)exit 1}exit 0}'
}

echo "LoreForge setup"
os=$(uname -s)

# The identity used outside any repository (what commits in private/ get), whatever
# folder this is run from.
gid() { git -C / config "$1" 2>/dev/null || true; }

# ── (a) prerequisites ────────────────────────────────────────────────
head_ "Needed"
have_git=0 have_identity=0
if [ "$os" = Darwin ]; then
  if xcode-select -p >/dev/null 2>&1; then say ok "Xcode command line tools"
  else say miss "Xcode command line tools → xcode-select --install"; fi
fi
if usable git; then
  have_git=1
  if [ -n "$(gid user.name)" ] && [ -n "$(gid user.email)" ]; then
    have_identity=1
    say ok "git, with your name and e-mail"
  else
    say miss "git identity → git config --global user.name \"…\"; git config --global user.email \"…\""
  fi
else
  if [ "$os" = Darwin ]; then say miss "git → xcode-select --install"; else say miss "git → sudo apt install git"; fi
fi
rustc_bin=$(command -v rustc 2>/dev/null || true)
[ -n "$rustc_bin" ] || { [ ! -x "${HOME}/.cargo/bin/rustc" ] || rustc_bin="${HOME}/.cargo/bin/rustc"; }
rust_v=""
[ -z "$rustc_bin" ] || rust_v=$("$rustc_bin" --version 2>/dev/null | awk '{print $2}' | sed 's/-.*//') || rust_v=""
if [ -n "$rust_v" ] && version_ge "$rust_v" 1.88; then say ok "Rust ${rust_v}"
elif [ -n "$rust_v" ]; then say miss "Rust 1.88 or newer (found ${rust_v}) → rustup update stable"
else say miss "Rust → curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"; fi
node_v=""
command -v node >/dev/null 2>&1 && node_v=$(node --version 2>/dev/null | sed 's/^v//') || true
if [ -n "$node_v" ] && version_ge "$node_v" 20.19; then say ok "Node ${node_v}"
else
  if [ "$os" = Darwin ]; then how="brew install node"; else how="https://nodejs.org"; fi
  say miss "Node 20.19 or newer (L-Course only) → ${how}"
fi
if usable python3; then say ok "python3 (commit checks)"
else
  if [ "$os" = Darwin ]; then say miss "python3 (commit checks) → xcode-select --install"
  else say miss "python3 (commit checks) → sudo apt install python3"; fi
fi

# ── (b) model engines (status commands only, no model call) ──────────
head_ "Models"
engine() { # name, then its status command
  local n=$1 out
  shift
  if ! command -v "$n" >/dev/null 2>&1; then say -- "${n}: not installed"; return; fi
  out=$(limited "$@" 2>/dev/null) || { say -- "${n}: installed, not signed in"; return; }
  case $n in
    claude) printf '%s' "$out" | grep -qE '"loggedIn"[[:space:]]*:[[:space:]]*false' && { say -- "${n}: installed, not signed in"; return; } ;;
    agy) [ -n "$out" ] || { say -- "${n}: installed, not signed in"; return; } ;;
  esac
  say ok "${n}: signed in"
}
engine claude claude auth status --json
engine agy agy models
engine codex codex login status
echo "  Missing is fine: set later in 齒輪 → 模型."

# ── (c) who you are ──────────────────────────────────────────────────
head_ "You"
profile="${private}/shared/profile.toml"
toml_value() { sed -nE "s/^$1[[:space:]]*=[[:space:]]*\"([^\"]*)\".*/\\1/p" "$profile" 2>/dev/null | head -n1; }
toml_string() { printf '%s' "$1" | tr -d '\000-\037' | sed 's/\\/\\\\/g; s/"/\\"/g'; }
if [ -f "$profile" ]; then
  have=$(toml_value id)
  say ok "profile: ${have:-no id} (kept)"
  [ -z "$id" ] || [ "$id" = "$have" ] || say note "--id ignored: edit ${profile} to change it"
  id=$have
  name=$(toml_value name)
elif [ $check = 1 ]; then
  say miss "profile → scripts/setup.sh"
else
  if [ -z "$id" ]; then
    while :; do
      ask "Your id (letters, digits, dash; Enter skips)"
      id=$(lower "$reply")
      [ -z "$id" ] || valid_id "$id" && break
      echo "    letters, digits, dash only"
    done
  fi
  if [ -z "$id" ]; then
    say skip "profile (apps call you the example user, ellrin)"
  else
    [ -n "$name" ] || { ask "Display name [${id}]"; name=${reply:-$id}; }
    [ -n "$field" ] || { ask "Your field, one line (Enter skips)"; field=$reply; }
    [ -n "$taiwan" ] || { ask "Convert Chinese replies to Taiwan Chinese? [y/N]"; case $reply in y|Y|yes) taiwan=1 ;; esac; }
    mkdir -p "${private}/shared"
    {
      echo "# 你是誰：所有 App 共用。"
      echo "id = \"${id}\""
      echo "name = \"$(toml_string "$name")\""
      if [ -n "$field" ]; then echo "field = \"$(toml_string "$field")\""
      else echo "# field = \"researcher in medical image analysis and deep learning\""; fi
      if [ -n "$taiwan" ]; then echo "chinese = \"taiwan\""; else echo "# chinese = \"taiwan\""; fi
    } >"$profile"
    say new "profile: ${id} (private/shared/profile.toml)"
  fi
fi

# ── (d) app folders ──────────────────────────────────────────────────
head_ "Data"
new="" kept=0 missing=""
for ex in "${root}"/private-example/*/; do
  app=$(basename "$ex")
  [ "$app" != shared ] || continue
  if [ -e "${private}/${app}" ]; then
    kept=$((kept + 1))
  elif [ $check = 1 ]; then
    missing="${missing} ${app}"
  else
    mkdir -p "$private"
    cp -R "${ex%/}" "${private}/${app}"
    new="${new} ${app}"
    # The same rule as lore-home `seed_app`: a fresh space belongs to you, not to the example user.
    space="${private}/${app}/space.toml"
    if [ -n "$id" ] && valid_id "$id" && [ -f "$space" ]; then
      sed "s/^members[[:space:]]*=[[:space:]]*\[[^]]*\]/members = [\"${id}\"]/" "$space" >"${space}.tmp" && mv "${space}.tmp" "$space"
    fi
  fi
done
[ -z "$new" ] || say new "private/:${new}"
[ $kept = 0 ] || say ok "${kept} folders already there (untouched)"
[ -z "$missing" ] || say miss "folders:${missing}"
space="${private}/KnowledgeBase/space.toml"
if [ -n "$id" ] && [ -f "$space" ] && ! grep -E '^members' "$space" | grep -qF "\"${id}\""; then
  say note "L-Brain: \"${id}\" is not in members of private/KnowledgeBase/space.toml (no reviews until added)"
fi

repos=$(private_repos)

# ── (f) leak guard (written before the first commit, so it is in it) ──
head_ "Leak guard"
deny="${private}/shared/deny-words.txt"
[ -f "$deny" ] || [ ! -f "${private}/deny-words.txt" ] || deny="${private}/deny-words.txt"
# A word the public repository already uses would block ordinary commits.
usable_word() {
  [ ${#1} -ge 4 ] || return 1
  [ $have_git = 1 ] && [ -e "${root}/.git" ] || return 0
  ! git -C "$root" grep -qiwF -e "$1" -- . 2>/dev/null
}
deny_words() {
  local email
  {
    printf '%s\n' "$id" "$name"
    if [ $have_git = 1 ]; then
      # Your identity everywhere, and the one set for this LoreForge folder.
      for email in "$(gid user.email)" "$(git -C "$root" config user.email 2>/dev/null || true)"; do
        printf '%s\n' "$email" "${email%%@*}"
      done
      gid user.name
      git -C "$root" config user.name 2>/dev/null || true
    fi
  } | awk 'NF && !seen[tolower($0)]++'
}
count_words() { grep -cvE '^[[:space:]]*(#|$)' "$1" 2>/dev/null || true; }
if [ -f "$deny" ]; then
  say ok "private words: $(count_words "$deny") in ${deny#"$private"/}"
elif [ $check = 1 ]; then
  say miss "private words → scripts/setup.sh"
elif [ -e "${private}/shared/.git" ]; then
  say note "no shared/deny-words.txt in your shared repository: add one to turn the check on"
elif [ -z "$id" ]; then
  say skip "private words (no profile yet)"
else
  mkdir -p "${private}/shared"
  {
    echo "# Words that must never be committed to the public repository. One regular expression per line."
    deny_words | while IFS= read -r w; do
      if usable_word "$w"; then printf '%s\n' "$w" | sed 's/[][\.*^$()+?{}|]/\\&/g'; fi
    done
  } >"$deny"
  say new "private words: $(count_words "$deny") in shared/deny-words.txt (add employer, course …)"
fi
if [ $have_git = 1 ] && [ -e "${root}/.git" ]; then
  if [ "$(git -C "$root" config --local core.hooksPath 2>/dev/null || true)" = scripts/hooks ]; then
    say ok "commit hooks on"
  elif [ $check = 1 ]; then
    say miss "commit hooks → sh scripts/install-hooks.sh"
  elif sh "${root}/scripts/install-hooks.sh" >/dev/null; then
    say new "commit hooks on"
  else
    say miss "commit hooks → sh scripts/install-hooks.sh"
  fi
fi

# ── (e) private git repository ───────────────────────────────────────
head_ "Private git repository"

write_gitignore() {
  [ ! -e "${private}/.gitignore" ] || return 0
  cat >"${private}/.gitignore" <<'IGNORE'
# written by scripts/setup.sh; change as you like
.DS_Store
*.tmp
*.swp
# caches and indexes (the apps rebuild them)
cache/
*.sqlite
*.sqlite3
*.sqlite-*
*.db
*.db-*
*.index
# the reading library's PDFs
LoreReader/library/
LoreReader/**/*.pdf
# fonts under licence
shared/fonts/
*.ttf
*.otf
*.ttc
*.woff
*.woff2
# keys and passwords
.env
.env.*
*.pem
*.p12
*.key
id_rsa*
id_ed25519*
credentials.toml
credentials.json
secrets.toml
secrets.json
secrets.yaml
# L-Shelf's catalog (file names and paths stay on this computer)
LoreShelf/
.lore-local-only
# models
*.gguf
IGNORE
}

first_commit() {
  git -C "$private" rev-parse --verify -q HEAD >/dev/null && return 0
  if [ $have_identity = 0 ]; then say skip "first commit (set your git identity, then scripts/sync.sh)"; return 0; fi
  git -C "$private" add -A
  local hit
  if ! hit=$(scan_staged "$private"); then
    git -C "$private" rm -r -q --cached . >/dev/null
    say stop "not committed, looks like a secret: ${hit}"
    return 0
  fi
  git -C "$private" commit -q -m "Set up private data" && say new "first commit"
}

# add_remote URL: refuses a public repository; pushes when the remote is empty.
add_remote() {
  local url=$1 visibility heads
  if [ -e "${root}/.git" ] && [ "$url" = "$(git -C "$root" config remote.origin.url 2>/dev/null || true)" ]; then
    say stop "that is the public LoreForge repository"
    return 1
  fi
  visibility=$(remote_visibility "$url")
  case $visibility in
    public) say stop "that repository is PUBLIC: not added"; return 1 ;;
    offline) say stop "not added or pushed, cannot tell whether it is public: go online (or gh auth login), then run setup again"; return 1 ;;
    other) say note "not on GitHub, not checked: make sure it is private" ;;
  esac
  if heads=$(git -C "$private" ls-remote --heads -- "$url" 2>/dev/null); then
    if [ -n "$heads" ]; then
      say stop "that repository already has data. To restore it: move private/ away, then git clone <url> private"
      return 1
    fi
  else
    say note "could not reach it now"
  fi
  git -C "$private" remote add origin "$url"
  push_first
}

push_first() {
  git -C "$private" rev-parse --verify -q HEAD >/dev/null || return 0
  if git -C "$private" push -q -u origin HEAD >/dev/null 2>&1; then say ok "pushed to your remote"
  else say note "not pushed yet: run scripts/sync.sh"; fi
}

create_on_github() {
  local repo
  command -v gh >/dev/null 2>&1 || { say skip "gh is not installed → https://cli.github.com"; return; }
  ask "Repository name [LoreForge-private]"
  repo=${reply:-LoreForge-private}
  ask "Create the PRIVATE GitHub repository ${repo}? [y/N]"
  case $reply in y|Y|yes) ;; *) say skip "not created"; return ;; esac
  if gh repo create "$repo" --private --source "$private" --remote origin </dev/null >/dev/null; then
    say new "private GitHub repository ${repo}"
    push_first
  else
    say stop "gh could not create it"
  fi
}

offer_remote() {
  local current
  current=$(git -C "$private" config remote.origin.url 2>/dev/null || true)
  if [ -n "$current" ]; then
    say ok "remote set (sync: scripts/sync.sh)"
    [ -z "$remote" ] || [ "$remote" = "$current" ] || say note "--remote ignored: origin already set"
    return 0
  fi
  if [ -n "$remote" ]; then add_remote "$remote" || true; return 0; fi
  if [ $check = 1 ] || [ $yes = 1 ]; then say -- "no remote: only on this computer"; return 0; fi
  ask "Back it up: paste a private repository URL, 'gh' to create one, Enter skips"
  case $reply in
    "") say -- "no remote: only on this computer" ;;
    gh) create_on_github ;;
    *) add_remote "$reply" || true ;;
  esac
}

nested=$(printf '%s\n' "$repos" | grep -vxF -e "$private" | grep . || true)
if [ $have_git = 0 ]; then
  say skip "git is missing"
elif [ -n "$nested" ]; then
  names=$(printf '%s\n' "$nested" | while IFS= read -r r; do printf '%s ' "${r#"$private"/}"; done)
  say ok "own repositories in private/: ${names}(left as they are; sync: scripts/sync.sh)"
elif [ -e "${private}/.git" ]; then
  say ok "private/ is a repository"
  if is_own_repo "$private"; then
    # Only finish what an earlier run of this script started; another repository is left as it is.
    if [ $check = 0 ] && grep -qs '^# written by scripts/setup.sh' "${private}/.gitignore"; then first_commit; fi
    offer_remote
  fi
elif [ $check = 1 ]; then
  say miss "private/ is not a repository → scripts/setup.sh"
elif [ ! -d "$private" ]; then
  say skip "nothing in private/ yet"
else
  if [ $yes = 1 ]; then reply=y; else ask "Keep private/ in its own git repository? [Y/n]"; [ -n "$reply" ] || [ $eof = 1 ] || reply=y; fi
  case $reply in
    y|Y|yes)
      write_gitignore
      git -C "$private" init -q
      git -C "$private" symbolic-ref HEAD refs/heads/main
      say new "private/ repository"
      first_commit
      offer_remote ;;
    *) say skip "no repository" ;;
  esac
fi

if [ $check = 0 ]; then
  head_ "Next"
  echo "  cd L-Brain && cargo run -p kb-server    # http://127.0.0.1:7700"
  echo "  scripts/install-apps.sh                 # Mac apps (README, Quick start)"
  echo "  scripts/sync.sh                         # back up private/"
fi
