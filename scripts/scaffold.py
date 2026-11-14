#!/usr/bin/env python3
"""Generate the Rust module tree mirroring go-src (1 .go file -> 1 .rs file)."""
import os, re, sys, json
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GO = os.path.join(ROOT, "go-src")
OUT = os.path.join(ROOT, "src")
KW = set("as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while async await dyn abstract become box do final macro override priv typeof unsized virtual yield try gen".split())
OS_SUFFIX = {"windows": "windows", "linux": "unix", "darwin": "unix", "unix": "unix", "nix": "unix", "bsd": "unix",
             "freebsd": None, "openbsd": None, "netbsd": None, "solaris": None, "illumos": None, "other": None}

def modname(s):
    s = s.replace("-", "_").replace(".", "_")
    return s + "_" if s in KW else s

pkgs = {}   # dir -> list of (rsmod, goname, lines, cfg, skip_reason)
for base in ("cmd", "internal"):
    for d, _, files in os.walk(os.path.join(GO, base)):
        rel = os.path.relpath(d, GO).replace("\\", "/")
        if "testdata" in rel: continue
        for f in sorted(files):
            if not f.endswith(".go") or f.endswith("_test.go"): continue
            stem = f[:-3]
            cfg, skip = None, None
            if stem.endswith("_gen"):
                skip = "msgp-generated serializer: replace with serde/rmp derive on the types"
            m = re.search(r"_([a-z0-9]+)$", stem)
            if m and m.group(1) in OS_SUFFIX:
                c = OS_SUFFIX[m.group(1)]
                if c is None: skip = f"platform-specific ({m.group(1)}); not compiled"
                else: cfg = c
            n = sum(1 for _ in open(os.path.join(d, f), encoding="utf8", errors="ignore"))
            pkgs.setdefault(rel, []).append((modname(stem), f, n, cfg, skip))

for r in list(pkgs):
    while "/" in r:
        r = os.path.dirname(r)
        pkgs.setdefault(r, [])
pkgs.setdefault("internal", []); pkgs.setdefault("cmd", pkgs.get("cmd", []))
manifest = {}
for rel, files in sorted(pkgs.items()):
    od = os.path.join(OUT, *rel.split("/"))
    os.makedirs(od, exist_ok=True)
    # sub-packages
    subs = sorted(r for r in pkgs if os.path.dirname(r) == rel)
    lines = [f"//! Go package `{rel}`. Files are glob re-exported to mimic Go's package-wide namespace.",
             "#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]", ""]
    for s in subs:
        lines.append(f"pub mod {modname(os.path.basename(s))};")
    for mod, goname, n, cfg, skip in files:
        attr = "#[cfg(%s)]\n" % cfg if cfg else ""
        if skip and not cfg:
            attr = "#[cfg(any())] // %s\n" % skip
        lines.append(f"{attr}mod {mod};")
        lines.append(f"{attr}pub use {mod}::*;")
        path = os.path.join(od, mod + ".rs")
        if not os.path.exists(path):
            with open(path, "w", encoding="utf8") as fh:
                fh.write(f"//! PORT OF go-src/{rel}/{goname} ({n} lines)\n")
                if skip: fh.write(f"//! SKIP: {skip}\n")
                fh.write("#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]\n")
                fh.write("use super::*;\nuse crate::prelude::*;\n\n// TODO(port)\n")
        manifest[f"{rel}/{goname}"] = {"rs": f"src/{rel}/{mod}.rs", "lines": n, "skip": skip, "cfg": cfg, "status": "todo" if not skip else "skip"}
    lines.append("")
    modrs = os.path.join(od, "mod.rs")
    open(modrs, "w", encoding="utf8").write("\n".join(lines))

# top-level
tops = sorted(set(r.split("/")[0] for r in pkgs))
internal_subs = sorted(set(r.split("/")[1] for r in pkgs if r.startswith("internal/") and r.count("/") >= 1))
# internal has no files itself -> need its own mod.rs
if "internal" not in pkgs:
    open(os.path.join(OUT, "internal", "mod.rs"), "w").write(
        "#![allow(unused, dead_code)]\n" + "".join(f"pub mod {modname(s)};\n" for s in internal_subs))
open(os.path.join(OUT, "lib.rs"), "w").write(
    "#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]\n"
    "pub mod prelude;\npub mod cmd;\npub mod internal;\n")
if not os.path.exists(os.path.join(OUT, "prelude.rs")):
    open(os.path.join(OUT, "prelude.rs"), "w").write(
        "//! Shared imports for every ported file. Add liberally.\n"
        "pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};\n"
        "pub use std::sync::{Arc, Mutex, RwLock};\n"
        "pub use std::time::{Duration, SystemTime};\n"
        "pub use bytes::Bytes;\n"
        "pub use serde::{Serialize, Deserialize};\n"
        "pub use anyhow::{anyhow, bail, Result as AResult};\n"
        "pub type Error = anyhow::Error;\n"
        "pub type Result<T> = std::result::Result<T, Error>;\n")
if not os.path.exists(os.path.join(OUT, "main.rs")):
    open(os.path.join(OUT, "main.rs"), "w").write(
        "//! PORT OF go-src/main.go\n"
        "#[tokio::main]\nasync fn main() {\n    // TODO(port): s3lite::cmd::main().await\n    todo!()\n}\n")
json.dump(manifest, open(os.path.join(ROOT, "port-manifest.json"), "w"), indent=1)
tot = sum(v["lines"] for v in manifest.values()); sk = sum(v["lines"] for v in manifest.values() if v["skip"])
print(f"{len(manifest)} files, {tot} go lines ({sk} skipped), {len(pkgs)} packages")
