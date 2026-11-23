"""Turn the inherent `impl <Type> { ... }` blocks of a type that lives in another crate into an extension trait + `impl Trait for <Type>`.
usage: traitify.py <Type[,Type...]> <crate-short> <stem-or-file> [...]
Methods keep their text; the trait gets the signatures (visibility and `const` dropped, `#[inline]` dropped). Associated consts go to the trait.
For a file in a stem directory the trait is re-exported from the stem's mod.rs (`pub use part::TraitName;`).
Top-level private structs/enums/type aliases of a changed file become `pub` (they appear in the signatures of the pub trait)."""
import os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
types = sys.argv[1].split(',')
crate = REPO + '/crates/s3lite-' + sys.argv[2] + '/src'
targets = sys.argv[3:]


def camel(s):
    return ''.join(w.capitalize() for w in re.split(r'[_]+', s) if w)


def split_sig(text):
    """text starts at `fn`/`async fn`...; returns (sig, rest) cut at the first `{` outside parens/brackets, or at `;`."""
    depth = 0
    i = 0
    angle = 0
    while i < len(text):
        c = text[i]
        if c in '([':
            depth += 1
        elif c in ')]':
            depth -= 1
        elif c == '{' and depth == 0:
            return text[:i], text[i:]
        elif c == ';' and depth == 0:
            return text[:i], text[i:]
        i += 1
    return text, ''


FN = re.compile(r'^    (?:pub(?:\([^)]*\))?\s+)?((?:(?:const|async|unsafe|extern "C")\s+)*)fn\s+(\w+)')
CONST = re.compile(r'^    (?:pub(?:\([^)]*\))?\s+)?const\s+(\w+)\s*:')


def process(path, stem_name, counter):
    text = open(path, encoding='utf8', newline='').read()
    lines = text.split('\n')
    out = []
    i = 0
    changed = False
    traits = []
    while i < len(lines):
        line = lines[i]
        m = re.match(r'^impl (%s) \{$' % '|'.join(types), line)
        if not m:
            out.append(line)
            i += 1
            continue
        ty = m.group(1)
        j = i + 1
        while lines[j] != '}':
            j += 1
        block = lines[i + 1 : j]
        counter[0] += 1
        tname = '%s%s%d' % (ty, camel(stem_name), counter[0])
        trait_items = []
        impl_items = []
        pending = []
        k = 0
        while k < len(block):
            ln = block[k]
            if ln.strip() == '' and not pending:
                impl_items.append(ln)
                k += 1
                continue
            if re.match(r'^    (///|//|#\[|#!\[)', ln):
                pending.append(ln)
                k += 1
                continue
            mc = CONST.match(ln)
            if mc:
                trait_items.extend(pending)
                impl_items = impl_items  # consts stay out of the impl
                # find end of the const (a line ending with `;`)
                text_c = ln
                while not text_c.rstrip().endswith(';'):
                    k += 1
                    text_c += '\n' + block[k]
                trait_items.append(re.sub(r'^    (?:pub(?:\([^)]*\))?\s+)?', '    ', text_c, count=1))
                pending = []
                k += 1
                continue
            mf = FN.match(ln)
            if not mf:
                raise SystemExit('%s: unknown item in impl %s: %r' % (path, ty, ln))
            # collect the item
            start = k
            end = k
            joined = ln
            # signature + body: find the end by indent
            sigtext = ln
            q = k
            # the signature ends at the first `{` at paren depth 0
            while True:
                sig, rest = split_sig('\n'.join(block[k : q + 1]))
                if rest:
                    break
                q += 1
            if rest.startswith(';'):
                end = q
            else:
                # balanced braces from the `{` to the end
                body = rest
                depth = 0
                idx = 0
                instr = False
                # plain brace counting that ignores strings, chars and comments
                full = '\n'.join(block[k:])
                pos = len(sig)
                depth = 0
                s = full
                p = pos
                n = len(s)
                while p < n:
                    c = s[p]
                    if c == '/' and p + 1 < n and s[p + 1] == '/':
                        while p < n and s[p] != '\n':
                            p += 1
                        continue
                    if c == '/' and p + 1 < n and s[p + 1] == '*':
                        p = s.index('*/', p + 2) + 2
                        continue
                    if c == 'r' and re.match(r'r#*"', s[p:p + 5]) and (p == 0 or not (s[p - 1].isalnum() or s[p - 1] == '_')):
                        hashes = re.match(r'r(#*)"', s[p:]).group(1)
                        close = '"' + hashes
                        p = s.index(close, p + 2 + len(hashes)) + len(close)
                        continue
                    if c == '"':
                        p += 1
                        while s[p] != '"':
                            if s[p] == '\\':
                                p += 1
                            p += 1
                        p += 1
                        continue
                    if c == "'":
                        mm = re.match(r"'(\\.[^']*|[^\\'])'", s[p:])
                        if mm:
                            p += len(mm.group(0))
                            continue
                        p += 1
                        continue
                    if c == '{':
                        depth += 1
                    elif c == '}':
                        depth -= 1
                        if depth == 0:
                            p += 1
                            break
                    p += 1
                consumed = s[:p]
                end = k + consumed.count('\n')
            item_lines = block[k : end + 1]
            # signature for the trait
            sig_full = '\n'.join(item_lines)
            sig_only, _ = split_sig(sig_full)
            sig_only = re.sub(r'^    (?:pub(?:\([^)]*\))?\s+)?', '    ', sig_only, count=1)
            sig_only = re.sub(r'^(    )const\s+', r'\1', sig_only)
            sig_only = re.sub(r'(?<![&\w])mut\s+(\w+)\s*:', lambda mo: mo.group(1) + ':', sig_only)
            sig_only = sig_only.rstrip()
            tattrs = [a for a in pending if not re.match(r'^\s*#\[(inline|cfg_attr|must_use)', a) or a.strip().startswith('#[must_use')]
            tattrs = [a for a in pending if not re.match(r'^\s*#\[inline', a)]
            trait_items.extend(tattrs)
            trait_items.append(sig_only + ';')
            # impl item: drop visibility and const
            first = re.sub(r'^    (?:pub(?:\([^)]*\))?\s+)?(const\s+)?', '    ', item_lines[0], count=1)
            impl_items.extend(pending)
            impl_items.append(first)
            impl_items.extend(item_lines[1:])
            pending = []
            k = end + 1
        if pending:
            impl_items.extend(pending)
        trait_text = ['/// Methods of `%s` that live in this crate (an extension of the type of a lower crate).' % ty, '#[allow(async_fn_in_trait)]', 'pub trait %s {' % tname]
        trait_text.extend(trait_items)
        trait_text.append('}')
        trait_text.append('')
        trait_text.append('impl %s for %s {' % (tname, ty))
        trait_text.extend(impl_items)
        trait_text.append('}')
        out.extend(trait_text)
        traits.append(tname)
        changed = True
        i = j + 1
    if changed:
        # private top-level items of the file become pub (they appear in pub signatures)
        res = []
        for ln in out:
            ln2 = re.sub(r'^(struct|enum|type|trait|union)\s', lambda mo: 'pub ' + mo.group(0), ln)
            res.append(ln2)
        open(path, 'w', encoding='utf8', newline='').write('\n'.join(res))
    return traits


def modrs_add(dirpath, partmod, traits):
    p = dirpath + '/mod.rs'
    t = open(p, encoding='utf8', newline='').read()
    if not t.endswith('\n'):
        t += '\n'
    t += 'pub use %s::{%s};\n' % (partmod, ', '.join(traits))
    open(p, 'w', encoding='utf8', newline='').write(t)


total = 0
for tg in targets:
    base = crate + '/' + tg
    counter = [0]
    if os.path.isdir(base):
        for f in sorted(os.listdir(base)):
            if f.endswith('.rs') and f != 'mod.rs':
                trs = process(base + '/' + f, tg, counter)
                if trs:
                    modrs_add(base, f[:-3], trs)
                    total += len(trs)
    else:
        p = base if base.endswith('.rs') else base + '.rs'
        trs = process(p, os.path.basename(p)[:-3], counter)
        total += len(trs)
print('traits created:', total)
