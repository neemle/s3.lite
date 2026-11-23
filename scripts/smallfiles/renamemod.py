"""Rename private module files to content names (DOS-93 iteration 6, step "mechanical names").

usage: renamemod.py [--apply] <rename list>      (from the repository root)
The list has one `<old file path> <new stem>` per line.  A file `a/b/old.rs` becomes `a/b/<new>.rs`; a folder module
`a/b/old/mod.rs` becomes `a/b/<new>/mod.rs`.  The word `old` is replaced as a whole word in the files of the same directory,
in the parent module file, and in every file of the crate that spells the path `<dir name>::old`.  A target name that already
exists in the directory is refused.  The moves are appended to RECUT_MAP (old -> new) for rekey3.py.
"""
import json
import os
import re
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")


def rust_files(root):
    for r, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in ("node_modules", "fixtures", ".git")]
        for f in files:
            if f.endswith(".rs"):
                yield os.path.join(r, f).replace(chr(92), "/")


def crate_of(path):
    parts = path.split("/")
    i = parts.index("crates")
    return "/".join(parts[: i + 2])


def read(p):
    with open(p, encoding="utf-8", newline="") as fh:
        return fh.read()


def write(p, t):
    with open(p, "w", encoding="utf-8", newline="") as fh:
        fh.write(t)


def main():
    apply = "--apply" in sys.argv
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    moved = []
    for line in open(args[0], encoding="utf8"):
        line = line.split("#")[0].strip()
        if not line:
            continue
        old_path, new = line.split()
        old_path = old_path.replace(chr(92), "/")
        is_dir = old_path.endswith("/mod.rs")
        mod_path = os.path.dirname(old_path) if is_dir else old_path
        d = os.path.dirname(mod_path)
        old = os.path.basename(mod_path)[: -3 if not is_dir else None]
        target = d + "/" + new + ("" if is_dir else ".rs")
        if os.path.exists(os.path.join(REPO, target)) or os.path.exists(os.path.join(REPO, d, new + ".rs")) or os.path.exists(os.path.join(REPO, d, new)):
            print("SKIP exists:", target)
            continue
        cdir = os.path.join(REPO, crate_of(old_path))
        dname = os.path.basename(d)
        rx_word = re.compile(r"\b%s\b" % re.escape(old))
        rx_path = re.compile(r"\b%s::%s\b" % (re.escape(dname), re.escape(old)))
        scope = set()
        for p in rust_files(os.path.join(REPO, d)):
            if os.path.dirname(p) == os.path.join(REPO, d).replace(chr(92), "/") or p.startswith(os.path.join(REPO, mod_path).replace(chr(92), "/") + "/"):
                scope.add(p)
        parent_mod = [os.path.join(REPO, d, "mod.rs").replace(chr(92), "/"), os.path.join(REPO, d + ".rs").replace(chr(92), "/")]
        for p in parent_mod:
            if os.path.exists(p):
                scope.add(p)
        for p in rust_files(cdir):
            if p not in scope and rx_path.search(read(p)):
                scope.add(p)
        if apply:
            for p in scope:
                t = read(p)
                t2 = rx_word.sub(new, t) if p in scope else t
                if t2 != t:
                    write(p, t2)
            os.rename(os.path.join(REPO, mod_path if is_dir else old_path), os.path.join(REPO, d + "/" + new + ("" if is_dir else ".rs")))
        if is_dir:
            for f in rust_files(os.path.join(REPO, d + "/" + new if apply else mod_path)):
                rel = os.path.relpath(f, REPO).replace(chr(92), "/")
                f_old = rel.replace("/" + new + "/", "/" + old + "/", 1) if apply else rel
                f_new = rel if apply else rel.replace("/" + old + "/", "/" + new + "/", 1)
                moved.append({"old": [f_old], "new": [[f_new, 1]]})
        else:
            moved.append({"old": [old_path], "new": [[target, 1]]})
        print(old_path, "->", target, "(%d files touched)" % len(scope))
    out = os.environ.get("RECUT_MAP")
    if apply and out:
        with open(out, "a", encoding="utf-8", newline="") as fh:
            for m in moved:
                fh.write(json.dumps(m) + chr(10))


if __name__ == "__main__":
    main()
