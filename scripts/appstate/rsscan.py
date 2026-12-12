#!/usr/bin/env python3
"""Small Rust source scanner shared by the AppState tools (census, ratchet, codemod).

It is not a parser: `blank()` replaces comments, string/char literals with spaces (same length, newlines kept) so that
regexes over the result only see code, and `module_statics()` finds module-level `static` items with their type and
initializer text.  Positions found in the blanked text index the original text one to one.
"""
import os
import re

CRATE_ROOTS = ("crates", "src", "tests", "examples")
SKIP_DIRS = {"target", ".git", "node_modules", "web", "vendor", ".check"}


def blank(text):
    """Return `text` with comments and literals blanked (length and line breaks preserved)."""
    out = list(text)
    n, i = len(text), 0
    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            j = text.find("\n", i)
            j = n if j < 0 else j
            _fill(out, i, j)
            i = j
        elif two == "/*":
            i = _block_comment(text, out, i)
        elif c == "r" and _raw_string_start(text, i):
            i = _raw_string(text, out, i)
        elif c == '"':
            i = _string(text, out, i)
        elif c == "'":
            i = _char_or_lifetime(text, out, i)
        else:
            i += 1
    return "".join(out)


def _fill(out, a, b):
    for k in range(a, b):
        if out[k] not in "\r\n":
            out[k] = " "


def _block_comment(text, out, i):
    depth, j, n = 0, i, len(text)
    while j < n:
        if text.startswith("/*", j):
            depth += 1
            j += 2
        elif text.startswith("*/", j):
            depth -= 1
            j += 2
            if depth == 0:
                break
        else:
            j += 1
    _fill(out, i, j)
    return j


def _raw_string_start(text, i):
    if i > 0 and (text[i - 1].isalnum() or text[i - 1] == "_"):
        return False
    m = re.compile(r'r(#*)"').match(text, i)
    return m is not None


def _raw_string(text, out, i):
    m = re.compile(r'r(#*)"').match(text, i)
    end = '"' + m.group(1)
    j = text.find(end, m.end())
    j = len(text) if j < 0 else j + len(end)
    _fill(out, i, j)
    return j


def _string(text, out, i):
    j, n = i + 1, len(text)
    while j < n and text[j] != '"':
        j += 2 if text[j] == "\\" else 1
    j = min(j + 1, n)
    _fill(out, i, j)
    return j


def _char_or_lifetime(text, out, i):
    m = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\r\n])'").match(text, i)
    if m:
        _fill(out, i, m.end())
        return m.end()
    return i + 1


STATIC_RE = re.compile(r"(?m)^(?P<ind>[ \t]*)(?P<vis>pub(?:\([^)]*\))?[ \t]+)?static[ \t]+(?P<mut>mut[ \t]+)?(?P<name>[A-Za-z_]\w*)[ \t]*:")


def _scan_to(code, i, stops):
    """Index of the first char in `stops` at bracket depth 0 from `i` (``->`` is not a closing angle)."""
    depth, n = 0, len(code)
    while i < n:
        c = code[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "<":
            depth += 1
        elif c == ">" and code[i - 1] != "-":
            depth -= 1
        elif depth <= 0 and c in stops:
            return i
        i += 1
    return -1


def module_statics(text, code=None):
    """Module-level (indent 0) `static` items: list of dicts name/vis/start/end/ty/init (offsets into `text`)."""
    code = blank(text) if code is None else code
    res = []
    for m in STATIC_RE.finditer(code):
        if m.group("ind"):
            continue
        eq = _scan_to(code, m.end(), "=;")
        if eq < 0 or code[eq] != "=":
            continue
        semi = _scan_to(code, eq + 1, ";")
        if semi < 0:
            continue
        res.append(dict(name=m.group("name"), vis=(m.group("vis") or "").strip(), start=m.start(), end=semi + 1,
                        ty=text[m.end():eq].strip(), init=text[eq + 1:semi].strip(), mut=bool(m.group("mut"))))
    return res


def is_test_path(rel):
    parts = rel.replace("\\", "/").split("/")
    dirs, base = parts[:-1], parts[-1]
    if parts[0] == "examples" or any(d == "tests" or d.endswith("_tests") for d in dirs):  # a cut test module is a folder `<unit>_tests/`
        return True
    return base == "tests.rs" or base.endswith(("_test.rs", "_tests.rs"))


def cfg_test_line(lines):
    """1-based line of the first `#[cfg(test)]` (code after it is test code), else None."""
    for i, line in enumerate(lines):
        if line.strip().startswith("#[cfg(test)]"):
            return i + 1
    return None


def rust_files(root, include_tests=True):
    """Yield (rel, abs) of every .rs file under crates/, src/, tests/, examples/ (rel uses '/')."""
    for top in CRATE_ROOTS:
        base = os.path.join(root, top)
        for dp, dns, fns in os.walk(base):
            dns[:] = [d for d in dns if d not in SKIP_DIRS]
            for fn in fns:
                if fn.endswith(".rs"):
                    p = os.path.join(dp, fn)
                    rel = os.path.relpath(p, root).replace("\\", "/")
                    if include_tests or not is_test_path(rel):
                        yield rel, p


def crate_of(rel):
    parts = rel.split("/")
    return parts[1] if parts[0] == "crates" and len(parts) > 1 else "root"


def read(path):
    with open(path, encoding="utf-8", errors="surrogateescape", newline="") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8", errors="surrogateescape", newline="") as f:
        f.write(text)
