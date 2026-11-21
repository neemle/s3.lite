#!/usr/bin/env python3
"""Appends texts to the administration dictionaries of the console (frontend/src/app/i18n/{en,uk}-admin.ts).

Usage: i18n_add.py FILE.py   where FILE.py defines KEYS = {'key': (en, uk), ...}; a text is a string, or a dict of the
plural forms ({'one': .., 'other': ..} for English, {'one','few','many','other'} for Ukrainian).
A key that is already there is skipped.
"""
import re, sys, pathlib

root = pathlib.Path(__file__).resolve().parent.parent / 'frontend/src/app/i18n'
ns = {}
exec(pathlib.Path(sys.argv[1]).read_text(encoding='utf-8'), ns)
keys = ns['KEYS']


def quote(text):
    backslash = chr(92)
    return "'" + text.replace(backslash, backslash * 2).replace("'", backslash + "'") + "'"


def render(value, plural_cast):
    if isinstance(value, dict):
        body = ', '.join(f'{form}: {quote(text)}' for form, text in value.items())
        return '{ ' + body + ' }' + (' as Message' if plural_cast else '')
    return quote(value)


for name, index, cast in (('en-admin.ts', 0, True), ('uk-admin.ts', 1, False)):
    path = root / name
    source = path.read_text(encoding='utf-8')
    lines = []
    for key, texts in keys.items():
        if f"'{key}':" in source:
            continue
        lines.append(f"  {quote(key)}: {render(texts[index], cast)},\n")
    if not lines:
        continue
    marker = '} satisfies Record<string, Message>;' if cast else '};'
    position = source.rindex(marker)
    with open(path, 'w', encoding='utf-8', newline='') as handle:
        handle.write(source[:position] + ''.join(lines) + source[position:])
    print(name, 'added', len(lines))
