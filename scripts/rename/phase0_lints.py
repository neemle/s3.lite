#!/usr/bin/env python3
"""Phase 0 of the naming codemod: switch the three naming lints of [workspace.lints.rust] to LEVEL (default warn)
and strip them from every file-level `#![allow(..)]`, so that rustc itself reports every definition that still has a
name of the original style.  Usage: phase0_lints.py [warn|deny]   (run from the repository root)."""
import re, subprocess, sys

LEVEL = sys.argv[1] if len(sys.argv) > 1 else 'warn'
LINTS = ('non_snake_case', 'non_camel_case_types', 'non_upper_case_globals')


def rw(path, fn):
    s = open(path, encoding='utf8', newline='').read()
    t = fn(s)
    if t != s:
        open(path, 'w', encoding='utf8', newline='').write(t)


def cargo(s):
    s = re.sub(r'(?m)^# The Go names of the ported code.*\n', '', s)
    for l in LINTS:
        s = re.sub(r'(?m)^%s = "(allow|warn|deny)"' % l, '%s = "%s"' % (l, LEVEL), s)
    return s


def allow(s):
    def one(m):
        items = [i.strip() for i in m.group(2).split(',') if i.strip()]
        keep = [i for i in items if i not in LINTS]
        if len(keep) == len(items):
            return m.group(0)
        return ('%s#![allow(%s)]' % (m.group(1), ', '.join(keep))) if keep else ''
    s = re.sub(r'(?m)^([ \t]*)#!\[allow\(([^\]]*?)\)\]\n?', lambda m: one(m) + ('\n' if one(m) and m.group(0).endswith('\n') else ''), s)
    return s


rw('Cargo.toml', cargo)
for f in subprocess.check_output(['git', 'grep', '-l', '-E', '|'.join(LINTS), '--', '*.rs']).decode().split():
    rw(f, allow)
