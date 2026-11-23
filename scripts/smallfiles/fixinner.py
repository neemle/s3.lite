"""Move inner attributes (`#![...]`) that a recut left below the first item back to the top of the file (DOS-93).
usage: fixinner.py          (every modified or new .rs file under crates/ of the working tree)"""
import os
import subprocess

files = subprocess.check_output(["git", "ls-files", "-m", "-o", "--exclude-standard", "crates"], text=True).split(chr(10))
NL = chr(10)
n = 0
for f in files:
    if not f.endswith(".rs") or not os.path.exists(f):
        continue
    L = open(f, encoding="utf8", newline="").read().split(NL)
    k = 0
    while k < len(L) and (L[k].startswith("//!") or L[k].strip() == ""):
        k += 1
    inner = [i for i, ln in enumerate(L) if i >= k and ln.startswith("#![")]
    if inner and any(L[j].strip() and not L[j].startswith("#![") and not L[j].startswith("//") for j in range(k, inner[0])):
        for i in reversed(inner):
            L.insert(k, L.pop(i))
        if L[k + len(inner)].strip() != "":
            L.insert(k + len(inner), "")
        open(f, "w", encoding="utf8", newline="").write(NL.join(L))
        n += 1
        print(f)
print(n)
