"""Rename the files and modules that still carry a `part_NN` slice number (`cmd_x_part_02_impl_y.rs` -> `cmd_x_impl_y.rs`).

The module name is replaced as a whole word in every Rust file of the crate (mod lines and paths).  The move is written to
the RECUT_MAP json lines file (old -> new) so that the coverage and clippy baselines can be re-keyed (rekey3.py).

usage: renameparts.py [--apply]       (from the repository root)
"""
import json
import os
import re
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
PART = re.compile(r"_part_\d+(?=_|$)")


def rust_files(root):
    for r, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in ("target", "node_modules", "fixtures", ".git")]
        for f in files:
            if f.endswith(".rs"):
                yield os.path.join(r, f).replace(chr(92), "/")


def main():
    apply = "--apply" in sys.argv
    crates = [os.path.join(REPO, "crates", c).replace(chr(92), "/") for c in sorted(os.listdir(os.path.join(REPO, "crates")))]
    moved = []
    for cdir in crates:
        renames = {}
        for p in rust_files(cdir):
            base = os.path.basename(p)[:-3]
            if base == "mod" or not PART.search(base):
                continue
            new = PART.sub("", base)
            target = os.path.join(os.path.dirname(p), new + ".rs").replace(chr(92), "/")
            k = 2
            while os.path.exists(target) or target in {v for v in renames.values()}:
                target = os.path.join(os.path.dirname(p), "%s_%d.rs" % (new, k)).replace(chr(92), "/")
                k += 1
            renames[p] = target
        if not renames:
            continue
        words = {os.path.basename(a)[:-3]: os.path.basename(b)[:-3] for a, b in renames.items()}
        rx = re.compile(r"\b(%s)\b" % "|".join(sorted((re.escape(w) for w in words), key=len, reverse=True)))
        if apply:
            for p in rust_files(cdir):
                with open(p, encoding="utf-8", newline="") as fh:
                    t = fh.read()
                t2 = rx.sub(lambda m: words[m.group(1)], t)
                if t2 != t:
                    with open(p, "w", encoding="utf-8", newline="") as fh:
                        fh.write(t2)
            for a, b in renames.items():
                os.rename(a, b)
        for a, b in renames.items():
            moved.append({"old": [os.path.relpath(a, REPO).replace(chr(92), "/")], "new": [[os.path.relpath(b, REPO).replace(chr(92), "/"), 1]]})
    print("renames", len(moved))
    out = os.environ.get("RECUT_MAP")
    if apply and out:
        with open(out, "a", encoding="utf-8", newline="") as fh:
            for m in moved:
                fh.write(json.dumps(m) + chr(10))


if __name__ == "__main__":
    main()
