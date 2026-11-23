"""Rename the files AND folders of chosen crates that still carry a `part_NN` slice number (`cmd_x_part_02_impl_y.rs` ->
`cmd_x_impl_y.rs`, `cmd_x_part_04_y/` -> `cmd_x_y/`) (DOS-93).  Like renameparts.py, but limited to the crates named on the command
line (parallel workers own other crates) and also for folders.  The module name is replaced as a whole word in every Rust file of
the crate; every moved file is written to the RECUT_MAP json lines file (old -> new) for rekey3.py.

usage: renamepartsin.py [--apply] <crate dir name> [...]      (from the repository root)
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
    names = [a for a in sys.argv[1:] if not a.startswith("--")]
    moved = []
    for cname in names:
        cdir = os.path.join(REPO, "crates", cname).replace(chr(92), "/")
        src = cdir + "/src"
        # new names of the folders (every folder level) and of the files
        dir_new = {}
        for r, dirs, files in os.walk(src):
            for d in dirs:
                if PART.search(d):
                    p = os.path.join(r, d).replace(chr(92), "/")
                    new = PART.sub("", d)
                    k = 2
                    while os.path.exists(os.path.join(r, new)) or new in {v for (pp, v) in dir_new.items() if os.path.dirname(pp) == os.path.dirname(p)}:
                        new = "%s_%d" % (PART.sub("", d), k)
                        k += 1
                    dir_new[p] = new
        file_new = {}
        taken = {}
        for p in rust_files(cdir):
            base = os.path.basename(p)[:-3]
            if base == "mod" or not PART.search(base):
                continue
            new = PART.sub("", base)
            d = os.path.dirname(p)
            used = taken.setdefault(d, set())
            cand, k = new, 2
            while os.path.exists(os.path.join(d, cand + ".rs")) or cand in used:
                cand = "%s_%d" % (new, k)
                k += 1
            used.add(cand)
            file_new[p] = cand
        words = {}
        for p, n in file_new.items():
            words[os.path.basename(p)[:-3]] = n
        for p, n in dir_new.items():
            words[os.path.basename(p)] = n
        if not words:
            continue

        def final(path):
            parts = path[len(cdir):].split("/")
            cur = cdir
            out = cdir
            for i, comp in enumerate(parts[1:], 1):
                cur = cur + "/" + comp
                if cur in dir_new and os.path.isdir(cur):
                    out += "/" + dir_new[cur]
                elif cur in file_new:
                    out += "/" + file_new[cur] + ".rs"
                else:
                    out += "/" + comp
            return out

        rx = re.compile(r"\b(%s)\b" % "|".join(sorted((re.escape(w) for w in words), key=len, reverse=True)))
        everything = list(rust_files(cdir))
        if apply:
            for p in everything:
                with open(p, encoding="utf-8", newline="") as fh:
                    t = fh.read()
                t2 = rx.sub(lambda m: words[m.group(1)], t)
                if t2 != t:
                    with open(p, "w", encoding="utf-8", newline="") as fh:
                        fh.write(t2)
        plan = [(p, final(p)) for p in everything if final(p) != p]
        if apply:
            for p, q in plan:
                os.makedirs(os.path.dirname(q), exist_ok=True)
                os.rename(p, q)
            for r, dirs, files in os.walk(src, topdown=False):
                for d in dirs:
                    full = os.path.join(r, d)
                    if not os.listdir(full):
                        os.rmdir(full)
        for p, q in plan:
            moved.append({"old": [os.path.relpath(p, REPO).replace(chr(92), "/")], "new": [[os.path.relpath(q, REPO).replace(chr(92), "/"), 1]]})
        print(cname, "renamed", len(plan), "files")
    out = os.environ.get("RECUT_MAP")
    if apply and out:
        with open(out, "a", encoding="utf-8", newline="") as fh:
            for m in moved:
                fh.write(json.dumps(m) + chr(10))


if __name__ == "__main__":
    main()
