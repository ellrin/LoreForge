"""Run with python3 scripts/test-index.py. A synthetic Git index only."""
from pathlib import Path
import subprocess
import sys
import tempfile

guard = Path(__file__).resolve().parent / "hooks/check-index.py"
with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    def git(*args):
        subprocess.run(["git", *args], cwd=d, check=True)

    git("init", "-q")
    deny = root / "private/shared/deny-words.txt"
    deny.parent.mkdir(parents=True)
    deny.write_text("# synthetic\n\nforbidden[0-9]+\n")
    def verify(name, content, blocked):
        git("read-tree", "--empty")
        p = root / name
        p.parent.mkdir(exist_ok=True, parents=True)
        p.write_bytes(content)
        git("add", "-f", "--", name)
        p.write_text("unstaged safe change")
        r = subprocess.run([sys.executable, guard], cwd=d, capture_output=True)
        assert (r.returncode != 0) == blocked, (name, r.stderr)
        assert b"forbidden" not in (r.stdout+r.stderr).lower()

    verify("private-example/demo.txt", b"ordinary", False)
    verify("private/\u6e2c\u8a66\nfile", b"abc", True)
    verify("plus", b"++Forbidden9", True)
    verify("forbidden9.txt", b"abc", True)
    verify("with space", bytes(5242881), True)
    verify("moved/prompts/local/task.md", b"abc", True)
    verify("copy.lore.json", b"abc", True)
    deny.write_text("[")
    verify("demo", b"abc", True)
    print("8 index checks passed")
