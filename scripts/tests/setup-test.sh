#!/bin/bash
# setup.sh, sync.sh and the private-word line of the commit hook, on a throwaway copy:
# its own HOME, local bare repositories as remotes, fake model and GitHub commands.
#   scripts/tests/setup-test.sh          (KEEP=1 keeps the folder and prints a first run)
set -eu
src=$(cd "$(dirname "$0")/../.." && pwd)
t=${TMPDIR:-/tmp}
tmp=$(cd "$(mktemp -d "${t%/}/lf-setup.XXXXXX")" && pwd -P)
[ -n "${KEEP:-}" ] || trap 'rm -rf "$tmp"' EXIT
unset LOREFORGE_HOME LOREFORGE_PRIVATE GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE XDG_CONFIG_HOME
export HOME="$tmp/home" GIT_CONFIG_NOSYSTEM=1
bin="$tmp/bin" remotes="$tmp/remotes"
mkdir -p "$HOME" "$bin" "$remotes"
export PATH="$bin:/usr/bin:/bin:/usr/sbin:/sbin"

fake() { printf '#!/bin/sh\n%s\n' "$2" >"$bin/$1"; chmod +x "$bin/$1"; }
fake claude 'echo "claude $*" >>"'"$tmp"'/calls"; echo "{\"loggedIn\": true}"'
fake codex 'echo "codex $*" >>"'"$tmp"'/calls"; exit 1'
fake rustc 'echo "rustc 1.90.0 (synthetic)"'
fake node 'echo v22.14.0'
fake gh 'echo "gh $*" >>"'"$tmp"'/calls"
case "$1 $2" in
  "repo view") case $3 in *public*) echo PUBLIC ;; *) echo PRIVATE ;; esac ;;
  "repo create")
    git init -q --bare "'"$remotes"'/$3.git"
    git -C "$6" remote add origin "'"$remotes"'/$3.git" ;;
esac'

# Put together here so the words are not in this file (words the repository uses are not denied).
who="wv""k-tester" mail="wv""kmail@example.invalid"
git config --global user.name "$who"
git config --global user.email "$mail"
git config --global init.defaultBranch main
# A GitHub-shaped URL that never leaves this computer.
git config --global "url.$remotes/.insteadOf" "https://github.com/qzx/"

# The public repository: the files under test, as they are in this work tree.
copy() {
  mkdir -p "$1"
  (cd "$src" && git ls-files -co --exclude-standard -- scripts private-example .gitignore | tar -cf - -T -) | tar -xf - -C "$1"
  git -C "$1" init -q
  git -C "$1" add -A
  git -C "$1" commit -q -m public
}

n=0
ok() { n=$((n + 1)); }
die() { echo "FAIL: $1" >&2; [ ! -f "$tmp/out" ] || cat "$tmp/out" >&2; exit 1; }
has() { grep -qF -e "$1" "$tmp/out" || die "output lacks: $1"; ok; }
hasnt() { ! grep -qF -e "$1" "$tmp/out" || die "output has: $1"; ok; }
run() { "$@" >"$tmp/out" 2>&1 </dev/null; }
# Every file under $1 with its content, repositories' configs and HEADs included.
snapshot() { (cd "$1" && find . -type f ! -path '*/.git/index' -exec cksum {} + | LC_ALL=C sort -k3); }

repo="$tmp/LoreForge"
copy "$repo"
# Nothing below may read the settings of the repository this was started from.
cd "$tmp"
p="$repo/private"

# ── --check on a fresh clone writes nothing ──
before=$(snapshot "$repo")
run "$repo/scripts/setup.sh" --check || die "--check"
has "miss  profile"
has "claude: signed in"
has "codex: installed, not signed in"
has "agy: not installed"
[ ! -e "$p" ] && [ "$before" = "$(snapshot "$repo")" ] || die "--check changed something"; ok

# ── first run ──
git init -q --bare "$remotes/mine.git"
run "$repo/scripts/setup.sh" --yes --id Qzx --name "Qzx Tester" --field 'synthetic "data"' --taiwan \
  --remote https://github.com/qzx/mine.git || die "first run"
[ -z "${KEEP:-}" ] || cp "$tmp/out" "$tmp/first-run.txt"
grep -qF 'id = "qzx"' "$p/shared/profile.toml" || die "profile id"
grep -qF 'field = "synthetic \"data\""' "$p/shared/profile.toml" || die "profile field"
grep -qE '^chinese = "taiwan"' "$p/shared/profile.toml" || die "profile chinese"
grep -qF 'members = ["qzx"]' "$p/KnowledgeBase/space.toml" || die "space member"
[ -f "$p/PaperComposer/profile/profile.toml" ] || die "paper workspace not seeded"
[ ! -e "$p/shared/fonts.toml" ] || die "shared defaults must stay in the example"
grep -qxF "${mail%.invalid}\\.invalid" "$p/shared/deny-words.txt" || die "deny e-mail"
grep -qxF "$who" "$p/shared/deny-words.txt" || die "deny name"
! grep -qxF 'qzx' "$p/shared/deny-words.txt" || die "a 3-letter word"
[ "$(git -C "$repo" config core.hooksPath)" = scripts/hooks ] || die "hooks"
[ "$(git -C "$p" rev-list --count HEAD)" = 1 ] || die "first commit"
git -C "$remotes/mine.git" rev-parse -q --verify main >/dev/null || die "not pushed"
[ -z "$(git -C "$p" status --porcelain)" ] || die "left uncommitted"
[ -z "$(git -C "$repo" status --porcelain)" ] || die "public repo dirtied"
ok

# ── second run changes nothing ──
before=$(snapshot "$repo"; snapshot "$remotes")
run "$repo/scripts/setup.sh" --yes --id qzx || die "second run"
[ "$before" = "$(snapshot "$repo"; snapshot "$remotes")" ] || die "second run changed something"; ok
run "$repo/scripts/setup.sh" --check || die "--check after"
has "profile: qzx (kept)"
has "remote set"
hasnt "miss  profile"

# ── sync ──
run "$repo/scripts/sync.sh" || die "sync clean"; has "up to date"
mkdir -p "$p/LoreReader/library" && echo pdf >"$p/LoreReader/library/a.pdf"
mkdir -p "$p/shared/docs" && echo note >"$p/shared/docs/note.md"
run "$repo/scripts/sync.sh" --status || die "status"; has "1 changed"
[ "$(git -C "$p" rev-list --count HEAD)" = 1 ] || die "--status committed"
run "$repo/scripts/sync.sh" || die "sync"; has "pushed"
git -C "$p" ls-files | grep -qF library/ && die "library PDF committed"; ok

key="sk-ant-$(printf 'a%.0s' $(seq 1 30))"
echo "k = $key" >"$p/shared/docs/oops.md"
head=$(git -C "$p" rev-parse HEAD)
if run "$repo/scripts/sync.sh"; then die "secret accepted"; fi
has "REFUSED"; hasnt "$key"
[ "$(git -C "$p" rev-parse HEAD)" = "$head" ] || die "secret committed"
# already committed by someone else: still not pushed
git -C "$p" add -A && git -C "$p" commit -q -m by-hand
if run "$repo/scripts/sync.sh"; then die "committed secret pushed"; fi
has "not pushed"
[ "$(git -C "$remotes/mine.git" rev-parse main)" = "$head" ] || die "secret reached the remote"; ok
git -C "$p" reset -q --hard "$head"

# conflict: stops, keeps the local commit, never forces
git clone -q "$remotes/mine.git" "$tmp/other"
echo theirs >"$tmp/other/shared/docs/note.md"
git -C "$tmp/other" commit -qam theirs && git -C "$tmp/other" push -q
theirs=$(git -C "$remotes/mine.git" rev-parse main)
echo mine >"$p/shared/docs/note.md"
if run "$repo/scripts/sync.sh"; then die "conflict not reported"; fi
has "CONFLICT"; has "note.md"
[ "$(cat "$p/shared/docs/note.md")" = mine ] && [ ! -e "$p/.git/rebase-merge" ] || die "conflict left a mess"
[ "$(git -C "$remotes/mine.git" rev-parse main)" = "$theirs" ] || die "remote rewritten"; ok

# ── public remote refused; gh creates only after a yes ──
r2="$tmp/two"
copy "$r2"
run "$r2/scripts/setup.sh" --yes --id daidai --remote https://github.com/qzx/public-notes || die "public run"
has "PUBLIC: not added"
[ -z "$(git -C "$r2/private" remote)" ] || die "public remote added"; ok
run "$r2/scripts/setup.sh" --yes --remote "$remotes/mine.git" || die "full remote"
has "already has data"
[ -z "$(git -C "$r2/private" remote)" ] || die "remote with data added"; ok
: >"$tmp/calls"
printf 'gh\n\nn\n' | "$r2/scripts/setup.sh" >"$tmp/out" 2>&1 || die "gh declined"
! grep -q "repo create" "$tmp/calls" || die "created without a yes"; ok
printf 'gh\nqzx-notes\ny\n' | "$r2/scripts/setup.sh" >"$tmp/out" 2>&1 || die "gh accepted"
grep -q "repo create qzx-notes --private" "$tmp/calls" || die "gh create"
git -C "$remotes/qzx-notes.git" rev-parse -q --verify main >/dev/null || die "gh: not pushed"; ok

# ── no gh answer: ask the host as a stranger (git is faked for https URLs only) ──
fake git 'case "$*" in *ls-remote*https://*)
  echo "$HOME|$GIT_TERMINAL_PROMPT|$*" >>"'"$tmp"'/probes"
  case $(cat "'"$tmp"'/answer") in
    readable) exit 0 ;;
    closed) echo "fatal: could not read Username for x: terminal prompts disabled" >&2; exit 128 ;;
    *) echo "fatal: unable to access x: Could not resolve host" >&2; exit 128 ;;
  esac ;;
esac
exec /usr/bin/git "$@"'
fake gh 'exit 1' # signed out
mine=$(git -C "$remotes/mine.git" rev-parse main)
git -C "$p" pull -q --rebase -X theirs
git -C "$p" config remote.origin.url https://github.com/qzx/mine.git
echo more >"$p/shared/docs/more.md"
echo readable >"$tmp/answer"
if run "$repo/scripts/sync.sh"; then die "readable remote accepted"; fi
has "PUBLIC"
echo offline >"$tmp/answer"
if run "$repo/scripts/sync.sh"; then die "offline pushed"; fi
has "cannot tell whether"
[ "$(git -C "$remotes/mine.git" rev-parse main)" = "$mine" ] || die "pushed without knowing"; ok
echo closed >"$tmp/answer"
run "$repo/scripts/sync.sh" || die "private by probe"; has "pushed"
grep -qF '/dev/null|0|-C / -c credential.helper= ls-remote --heads -- https://github.com/qzx/mine.git' "$tmp/probes" || die "probe not anonymous"; ok

r5="$tmp/five"
copy "$r5"
git init -q --bare "$remotes/fresh.git"
echo readable >"$tmp/answer"
run "$r5/scripts/setup.sh" --yes --id daidai --remote git@gitlab.com:qzx/fresh.git || die "gitlab run"
has "PUBLIC: not added"
grep -qF -- '-- https://gitlab.com/qzx/fresh.git' "$tmp/probes" || die "ssh url not probed as https"
echo offline >"$tmp/answer"
run "$r5/scripts/setup.sh" --yes --remote ssh://git@bitbucket.org/qzx/fresh.git || die "bitbucket run"
has "cannot tell whether"
[ -z "$(git -C "$r5/private" remote)" ] || die "remote added without knowing"; ok
rm "$bin/git"

# ── a stash that clashes on the way back: stop, never commit the markers ──
git clone -q "$remotes/fresh.git" "$tmp/stash-seed"
git -C "$tmp/stash-seed" commit -q --allow-empty -m seed
echo base >"$tmp/stash-seed/note.md"; echo a >"$tmp/stash-seed/other.md"
git -C "$tmp/stash-seed" add -A && git -C "$tmp/stash-seed" commit -qm base && git -C "$tmp/stash-seed" push -q origin HEAD:main
r6="$tmp/six"
copy "$r6"
s="$r6/private"
git clone -q "$remotes/fresh.git" "$s"
echo theirs >"$tmp/stash-seed/note.md"
git -C "$tmp/stash-seed" commit -qam theirs && git -C "$tmp/stash-seed" push -q origin HEAD:main
# something writes while sync runs
printf '#!/bin/sh\necho mine >note.md\nrm "$0"\n' >"$s/.git/hooks/post-commit"; chmod +x "$s/.git/hooks/post-commit"
echo b >"$s/other.md"
if run "$r6/scripts/sync.sh"; then die "stash conflict not reported"; fi
has "CONFLICT in note.md"
head=$(git -C "$s" rev-parse HEAD)
if run "$r6/scripts/sync.sh"; then die "conflict markers accepted"; fi
has "CONFLICT in note.md"
[ "$(git -C "$s" rev-parse HEAD)" = "$head" ] || die "markers committed"
! git -C "$remotes/fresh.git" show main:note.md | grep -q '^<<<<<<<' || die "markers pushed"; ok

# ── interactive: everything skippable ──
r3="$tmp/three"
copy "$r3"
printf '\nn\n' | "$r3/scripts/setup.sh" >"$tmp/out" 2>&1 || die "skip all"
has "skip  profile"
[ ! -e "$r3/private/shared" ] && [ ! -e "$r3/private/.git" ] || die "skipped, yet written"
grep -qF 'members = ["ellrin"]' "$r3/private/KnowledgeBase/space.toml" || die "example member"
# the commit hook says so when the private-word check is off
(cd "$r3" && echo x >plain.txt && git add plain.txt && git commit -qm x) >"$tmp/out" 2>&1 || die "commit"
has "private-word check is off"

# ── the author's layout: one repository per folder, nothing initialised around them ──
r4="$tmp/four"
copy "$r4"
q="$r4/private"
mkdir -p "$q/shared" "$q/KnowledgeBase"
printf 'id = "ellrin"\n' >"$q/shared/profile.toml"
printf 'id = "personal"\nmembers = ["daidai"]\n' >"$q/KnowledgeBase/space.toml"
for d in shared KnowledgeBase; do
  git init -q --bare "$remotes/$d.git"
  git -C "$q/$d" init -q && git -C "$q/$d" add -A && git -C "$q/$d" commit -qm mine
  git -C "$q/$d" remote add origin "$remotes/$d.git"
  git -C "$q/$d" push -q -u origin main
done
before=$(snapshot "$q/shared"; snapshot "$q/KnowledgeBase")
run "$r4/scripts/setup.sh" --yes --id daidai --remote "$remotes/unused.git" || die "author run"
has "own repositories in private/: KnowledgeBase shared"
has "is not in members"
[ ! -e "$q/.git" ] && [ ! -e "$q/.gitignore" ] || die "initialised around repositories"
[ "$before" = "$(snapshot "$q/shared"; snapshot "$q/KnowledgeBase")" ] || die "existing repositories changed"; ok
echo new >"$q/KnowledgeBase/n.txt"
run "$r4/scripts/sync.sh" || die "multi sync"
has "KnowledgeBase"; has "pushed"
git -C "$remotes/KnowledgeBase.git" show main:n.txt >/dev/null || die "multi: not pushed"; ok
git -C "$q/shared" remote remove origin
run "$r4/scripts/sync.sh" || die "no remote"; has "no remote"

# ── install-apps.sh: one app failing does not stop the others (macOS; nothing real is run) ──
if [ -x /bin/zsh ]; then
  for c in security codesign osascript sleep; do fake "$c" 'exit 0'; done
  fake npm 'echo "npm $*" >>"'"$tmp"'/builds"'
  fake cargo 'app=$(basename "$(dirname "$(dirname "$PWD")")")
echo "cargo $app" >>"'"$tmp"'/builds"
[ "$app" != L-Slide ] || exit 1
mkdir -p "../../target/release/bundle/macos/$app.app"'
  for a in L-Slide L-Course L-Brain; do
    mkdir -p "$repo/$a/apps/desktop" "$tmp/Applications"
    echo '{ "identifier": "example.synthetic" }' >"$repo/$a/apps/desktop/tauri.conf.json"
  done
  mkdir -p "$repo/L-Course/web"
  if LOREFORGE_APPS_DIR="$tmp/Applications" run /bin/zsh "$repo/scripts/install-apps.sh" --no-dock L-Slide L-Course L-Brain; then die "failure hidden"; fi
  has "失敗：L-Slide"
  [ -d "$tmp/Applications/L-Course.app" ] && [ -d "$tmp/Applications/L-Brain.app" ] || die "others not installed"
  [ "$(sed -n '2,4p' "$tmp/builds" | tr '\n' ',')" = "npm ci,npm run build,cargo L-Course," ] || die "web not built before the app"; ok
fi

! grep -E '^(claude|codex) ' "$tmp/calls" | grep -vE 'auth status|login status' || die "a model was called"
echo "setup-test: ${n} checks passed"
[ -z "${KEEP:-}" ] || echo "kept: $tmp"
