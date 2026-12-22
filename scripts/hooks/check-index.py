"""Check staged blobs without printing matched paths, private words or lines."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile


def git(*args):
    return subprocess.check_output(("git", *args), stderr=subprocess.DEVNULL)


def stop(reason):
    sys.exit("pre-commit: " + reason)


def check():
    # No renames: a move into the public tree is a fresh addition.
    diff = ("diff", "--cached", "--no-renames", "--no-ext-diff", "--no-textconv",
            "--diff-filter=ACMRT", "--no-color")
    fields = git(*diff, "--raw", "--no-abbrev", "-z").split(b"\0")
    paths = fields[1::2]
    for entry, path in zip(fields[::2], paths):
        _, mode, _, oid, _ = entry.split()
        name = path.lower()
        parts = name.split(b"/")
        if (b"private" in parts or mode in (b"120000", b"160000")
                or parts[-1] in (b".env", b"engine.toml", b"transcript.jsonl", b"session.json")
                or name.endswith((b".sqlite", b".sqlite3", b".db", b".gguf", b".lore.json"))
                or any(folder in b"/" + name for folder in
                       (b"/prompts/local/", b"/draft/records/", b"/venues/"))):
            stop("private data, runtime files or links cannot enter the public tree.")
        if int(git("cat-file", "-s", oid)) > 5 * 1024 * 1024:
            stop("a staged blob exceeds 5 MiB.")

    private = Path(os.environ.get("LOREFORGE_PRIVATE") or "private")
    deny = private / "shared/deny-words.txt"
    if not deny.exists():
        deny = private / "deny-words.txt"
    if not paths:
        return
    words = [s for s in deny.read_bytes().splitlines() if s.strip() and not s.lstrip().startswith(b"#")] if deny.exists() else []
    if not words:
        print("pre-commit: private-word check is off (add words to private/shared/deny-words.txt, "
              "or run scripts/setup.sh).", file=sys.stderr)
        return
    # Distinct indicator avoids confusing +++ file headers with additions beginning in '+'.
    patch = git(*diff, "--text", "--output-indicator-new=>", "-U0")
    added = (line[1:] for line in patch.split(b"\n") if line.startswith(b">"))
    with tempfile.TemporaryFile() as patterns:
        patterns.write(b"\n".join(words) + b"\n")
        patterns.seek(0)
        fd = patterns.fileno()
        result = subprocess.run(["grep", "-aiwE", "-f", f"/dev/fd/{fd}"], pass_fds=(fd,),
                                input=b"\n".join([*paths, *added]) + b"\n",
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if result.returncode == 0:
        stop("private word in a staged path or addition. Review the index locally.")
    if result.returncode != 1:
        stop("cannot check private words. Check the private regular expressions.")


if __name__ == "__main__":
    try:
        check()
    except (OSError, subprocess.CalledProcessError, ValueError):
        stop("could not verify the index or read the private list.")
