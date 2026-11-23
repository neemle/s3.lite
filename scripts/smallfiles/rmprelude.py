"""Delete the `prelude` modules nobody names any more (DOS-94: no preludes).

A prelude module is the module `prelude` of a crate root (a file prelude.rs, a folder, or an inline `mod prelude { .. }` in lib.rs).
It goes when no Rust source of the workspace has a path through it (`prelude::`, `crate::prelude`, `s3lite_x::prelude`).

usage: rmprelude.py [--apply]       (from the repository root)
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rsx import parse_items  # noqa: E402

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")


def rust_files(root):
    for r, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in ("target", "node_modules", "fixtures", ".git")]
        for f in files:
            if f.endswith(".rs"):
                yield os.path.join(r, f).replace(chr(92), "/")


def read(p):
    with open(p, encoding="utf-8", newline="") as fh:
        return fh.read()


def main():
    apply = "--apply" in sys.argv
    files = {p: read(p) for p in rust_files(REPO + "/crates")}
    removed = 0
    for cdir in sorted(os.listdir(REPO + "/crates")):
        base = "%s/crates/%s/src" % (REPO, cdir)
        lib = base + "/lib.rs"
        if not os.path.isfile(lib):
            continue
        ident = cdir.replace("-", "_")
        text = files[lib]
        items = parse_items(text)
        hit = [it for it in items if it.kind == "mod" and it.name == "prelude"]
        if not hit:
            continue
        item = hit[0]
        own = [p for p in files if p.startswith(base + "/prelude")]
        inner = re.compile(r"(?<![A-Za-z0-9_])(?:crate|super|self)::prelude|(?<![A-Za-z0-9_:])prelude::")
        outer = re.compile(r"(?<![A-Za-z0-9_])%s::prelude" % ident)
        used = []
        for p, t in files.items():
            if p in own:
                continue
            body = t
            if p == lib:
                body = t[: item.start] + t[item.end :]
            if (p.startswith(base + "/") and inner.search(body)) or outer.search(body):
                used.append(p)
        if used:
            print("keep", cdir, "named by", len(used), "files", os.path.relpath(used[0], REPO))
            continue
        print("remove", cdir)
        removed += 1
        if apply:
            new = text[: item.start].rstrip(chr(10)) + chr(10) + text[item.end :].lstrip(chr(10))
            with open(lib, "w", encoding="utf-8", newline="") as fh:
                fh.write(new)
            for p in own:
                os.remove(p)
            pdir = base + "/prelude"
            if os.path.isdir(pdir):
                try:
                    os.rmdir(pdir)
                except OSError:
                    pass
    print("preludes removed:", removed)


if __name__ == "__main__":
    main()
