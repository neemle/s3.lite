"""Small Rust source scanner shared by the smallfiles tools (unglob.py, recut.py).

It is lexical on purpose: it knows comments, strings, chars, lifetimes, identifiers and brackets, and splits a module body
into top-level items.  Nothing here needs rustc.
"""
import re

TOKEN = re.compile(
    r"""
    (?P<lc>//[^\n]*)
  | (?P<bc>/\*)
  | (?P<rs>b?r\#*")
  | (?P<st>b?"(?:\\.|[^"\\])*")
  | (?P<ch>b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\n])')
  | (?P<lt>'[A-Za-z_][A-Za-z0-9_]*)
  | (?P<id>(?:r\#)?[A-Za-z_][A-Za-z0-9_]*)
  | (?P<num>[0-9][0-9A-Za-z_]*)
  | (?P<p>[^\s])
    """,
    re.X | re.S,
)


class Tok:
    __slots__ = ("k", "s", "e", "t")

    def __init__(self, k, s, e, t):
        self.k = k
        self.s = s
        self.e = e
        self.t = t

    def __repr__(self):
        return "%s:%r" % (self.k, self.t)


def scan(text, keep_comments=True):
    toks = []
    pos = 0
    n = len(text)
    ws = re.compile(r"\s+")
    while pos < n:
        m = ws.match(text, pos)
        if m:
            pos = m.end()
            continue
        m = TOKEN.match(text, pos)
        if not m:
            pos += 1
            continue
        k = m.lastgroup
        s = m.start()
        e = m.end()
        if k == "bc":
            depth = 1
            i = e
            while i < n and depth:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            e = i
            k = "cm"
        elif k == "lc":
            k = "cm"
        elif k == "rs":
            hashes = m.group("rs").count("#")
            close = '"' + "#" * hashes
            j = text.find(close, e)
            e = n if j < 0 else j + len(close)
            k = "st"
        if k == "cm" and not keep_comments:
            pos = e
            continue
        toks.append(Tok(k, s, e, text[s:e]))
        pos = e
    return toks


OPEN = {"(": ")", "[": "]", "{": "}"}
CLOSE = {")", "]", "}"}


def match_close(toks, i):
    """index of the bracket token that closes toks[i] (an opening bracket)"""
    depth = 0
    for j in range(i, len(toks)):
        t = toks[j]
        if t.k == "p":
            if t.t in OPEN:
                depth += 1
            elif t.t in CLOSE:
                depth -= 1
                if depth == 0:
                    return j
    return len(toks) - 1


VIS_RX = re.compile(r"pub(?:\s*\([^)]*\))?")
QUALIFIERS = {"async", "unsafe", "const", "extern", "default", "safe"}
BLOCK_ITEMS = {"fn", "impl", "trait", "mod", "enum", "union", "struct"}


class Item:
    def __init__(self):
        self.kind = None
        self.name = None
        self.vis = ""
        self.start = 0  # including leading attributes, docs and comments
        self.astart = 0  # first attribute (or the item itself): leading comments excluded
        self.head = 0  # first token of the item proper (after attrs)
        self.end = 0
        self.attrs = []
        self.cfg_test = False
        self.trait = None
        self.self_ty = None
        self.text = ""
        self.macro_export = False
        self.macro_name = None
        self.toks = []

    def __repr__(self):
        return "<%s %s %s>" % (self.kind, self.name, self.vis)


def parse_items(text, lo=0, hi=None, toks=None):
    """Top-level items of text[lo:hi] (a file or the inside of an inline module).  toks may be the scan of the whole text."""
    if toks is None:
        toks = scan(text)
    if hi is None:
        hi = len(text)
    ts = [t for t in toks if t.s >= lo and t.e <= hi]
    items = []
    i = 0
    n = len(ts)
    while i < n:
        # leading trivia: comments and attributes
        j = i
        attrs = []
        lead = ts[i].s
        astart = None
        pseudo = None
        while j < n:
            t = ts[j]
            if t.k == "cm":
                j += 1
                continue
            if t.k == "p" and t.t == "#":
                k = j + 1
                inner = k < n and ts[k].k == "p" and ts[k].t == "!"
                if inner:
                    k += 1
                if k < n and ts[k].t == "[":
                    c = match_close(ts, k)
                    if inner:
                        pseudo = (j, c)
                        break
                    if astart is None:
                        astart = t.s
                    attrs.append(text[ts[j].s : ts[c].e])
                    j = c + 1
                    continue
            break
        if pseudo is not None:
            pj, pc = pseudo
            it = Item()
            it.kind = "inner_attr"
            it.start = lead
            it.astart = ts[pj].s
            it.head = ts[pj].s
            it.end = ts[pc].e
            it.text = text[it.start : it.end]
            it.toks = ts[i : pc + 1]
            items.append(it)
            i = pc + 1
            continue
        if j >= n:
            it = Item()
            it.kind = "trivia"
            it.start = it.astart = it.head = ts[i].s
            it.end = ts[n - 1].e
            it.text = text[it.start : it.end]
            it.toks = ts[i:n]
            items.append(it)
            break
        head = j
        it = Item()
        it.attrs = attrs
        it.head = ts[head].s
        # visibility
        k = j
        if ts[k].t == "pub":
            vs = k
            k += 1
            if k < n and ts[k].t == "(":
                c = match_close(ts, k)
                k = c + 1
            it.vis = text[ts[vs].s : ts[k - 1].e]
        elif ts[k].t == "macro_rules" and k + 1 < n and ts[k + 1].t == "!":
            pass
        # qualifiers
        q = k
        while q < n and ts[q].t in QUALIFIERS and ts[q].k == "id":
            # `const` followed by a name is a const item, `unsafe impl`, `extern "C" fn`, `extern crate`
            nxt = ts[q + 1] if q + 1 < n else None
            if ts[q].t == "const" and nxt is not None and not (nxt.t in ("fn", "unsafe", "async", "extern")):
                break
            if ts[q].t == "extern" and nxt is not None and nxt.k == "st":
                q += 2
                continue
            if ts[q].t == "extern" and nxt is not None and nxt.t == "crate":
                break
            q += 1
        kw = ts[q] if q < n else None
        kind = kw.t if kw is not None else None
        if kw is not None and kw.t == "{":
            kind = "extern"
        end_idx = None
        if kind in ("fn", "impl", "trait", "mod", "enum", "union", "struct", "type", "const", "static", "use", "extern"):
            pass
        elif kind == "macro_rules":
            kind = "macro_rules"
        elif kw is not None and kw.k == "id" and q + 1 < n and ts[q + 1].t == "!":
            kind = "macro_call"
        else:
            kind = "unknown"
        it.kind = kind
        # find the end of the item
        depth = 0
        m = q
        end_idx = None
        while m < n:
            t = ts[m]
            if t.k == "p":
                if t.t in OPEN:
                    c = match_close(ts, m)
                    if t.t == "{" and depth == 0 and kind in BLOCK_ITEMS or (t.t == "{" and kind in ("macro_rules", "macro_call", "extern")):
                        end_idx = c
                        break
                    m = c + 1
                    continue
                if t.t == ";":
                    end_idx = m
                    break
            m += 1
        if end_idx is None:
            end_idx = n - 1
        # a `const X: T = S { .. };` ends at the `;` (handled: braces of non-block kinds are skipped by match_close)
        it.start = lead
        it.astart = astart if astart is not None else ts[head].s
        it.end = ts[end_idx].e
        it.toks = ts[i : end_idx + 1]
        it.text = text[it.start : it.end]
        it.cfg_test = any(re.match(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]", a) for a in attrs)
        it.macro_export = any("macro_export" in a for a in attrs)
        # name
        if kind in ("fn", "struct", "enum", "union", "trait", "type", "const", "static", "mod"):
            nm = ts[q + 1] if q + 1 < n else None
            it.name = nm.t if nm is not None and nm.k == "id" else None
            if kind == "const" and it.name == "_":
                it.name = None
        elif kind == "macro_call":
            it.macro_name = ts[q].t
        elif kind == "macro_rules":
            it.name = ts[q + 2].t if q + 2 < n else None
        elif kind == "impl":
            parse_impl_header(it, ts, q, end_idx, text)
        it.q = q
        items.append(it)
        i = end_idx + 1
    return items


def parse_impl_header(it, ts, q, end_idx, text):
    # tokens after `impl` up to `{` (or `where`)
    i = q + 1
    n = len(ts)
    if i < n and ts[i].t == "<":
        d = 0
        while i < n:
            if ts[i].t == "<":
                d += 1
            elif ts[i].t == ">":
                d -= 1
                if d == 0:
                    i += 1
                    break
            i += 1
    hdr = []
    depth = 0
    while i < n and not (ts[i].t == "{" and depth == 0) and not (ts[i].t == "where" and depth == 0):
        t = ts[i]
        if t.t in ("<", "(", "["):
            depth += 1
        elif t.t in (">", ")", "]"):
            depth -= 1
        hdr.append((t, depth))
        i += 1
    # split at `for` at depth 0 (not HRTB: `for<`)
    split = None
    for idx, (t, d) in enumerate(hdr):
        if t.t == "for" and d == 0 and not (idx + 1 < len(hdr) and hdr[idx + 1][0].t == "<"):
            split = idx
            break
    if split is None:
        it.self_ty = base_type([t for t, d in hdr])
        it.trait = None
    else:
        it.trait = base_type([t for t, d in hdr[:split]])
        it.self_ty = base_type([t for t, d in hdr[split + 1 :]])


def base_type(tokens):
    """Last identifier of the leading path of a type: `crate::a::Foo<T>` -> Foo; references and dyn skipped."""
    last = None
    for t in tokens:
        if t.k == "id" and t.t in ("dyn", "mut", "const", "unsafe"):
            continue
        if t.k == "lt":
            continue
        if t.k == "p" and t.t in ("&", "*", "!"):
            continue
        if t.k == "id":
            last = t.t
            continue
        if t.k == "p" and t.t == ":":
            continue
        break
    return last


def use_tree(text, toks):
    """Flatten the tokens of a `use` declaration (without the leading `use` and trailing `;`) into
    [(segments, alias, glob)].  `self` in a group is the group's own path."""
    out = []

    def parse(i, prefix):
        # parse one tree starting at i; returns next index
        segs = list(prefix)
        n = len(toks)
        while i < n:
            t = toks[i]
            if t.k == "id" or (t.k == "p" and t.t == "::"):
                if t.k == "id":
                    segs.append(t.t)
                i += 1
                if i < n and toks[i].t == ":" and i + 1 < n and toks[i + 1].t == ":":
                    i += 2
                    continue
                # end of path
                alias = None
                if i < n and toks[i].t == "as" and i + 1 < n:
                    alias = toks[i + 1].t
                    i += 2
                if segs and segs[-1] == "self" and len(segs) > 1:
                    segs = segs[:-1]
                out.append((tuple(segs), alias, False))
                return i
            if t.k == "p" and t.t == ":":
                i += 1
                continue
            if t.k == "p" and t.t == "*":
                out.append((tuple(segs), None, True))
                return i + 1
            if t.k == "p" and t.t == "{":
                c = match_close(toks, i)
                j = i + 1
                while j < c:
                    j = parse(j, segs)
                    if j < c and toks[j].t == ",":
                        j += 1
                return c + 1
            i += 1
        return i

    parse(0, [])
    return out


def parse_use(item):
    """Items of kind `use`: list of (segments, alias, glob)"""
    ts = [t for t in item.toks if t.k != "cm"]
    # skip attrs: they are `#` `[` ... `]`
    i = 0
    while i < len(ts) and ts[i].t == "#":
        j = i + 1
        if j < len(ts) and ts[j].t == "!":
            j += 1
        c = match_close(ts, j)
        i = c + 1
    # skip vis
    if i < len(ts) and ts[i].t == "pub":
        i += 1
        if i < len(ts) and ts[i].t == "(":
            i = match_close(ts, i) + 1
    assert ts[i].t == "use", item.text[:80]
    body = ts[i + 1 :]
    if body and body[-1].t == ";":
        body = body[:-1]
    return use_tree(None, body)


def snake(name):
    s = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    s = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s)
    return s.lower()


def line_count(text):
    return text.count("\n") + (0 if text.endswith("\n") or not text else 1)


FMT_ARG = re.compile(r"(?<!\{)\{([A-Za-z_][A-Za-z0-9_]*)(?::[^{}]*)?\}")


def fmt_idents(string_text):
    """identifiers captured by inline format arguments: "{name}" and "{name:?}" """
    return set(FMT_ARG.findall(string_text))
