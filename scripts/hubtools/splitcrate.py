"""Cut a crate of the engine (Go-port layout: lib.rs = name environment + `pub mod <stem>; pub use <stem>::*;`) into two crates.
usage: splitcrate.py <from-short> <new-short> "<description>" <below|above> <stem>[,<stem>...] [<lowered-name>,...]
  below: the new crate sits UNDER <from> (<from> depends on it and re-exports it, paths stay valid);
  above: the new crate sits OVER <from> (it depends on <from> and re-exports it; the facade must re-export the new crate).
A stem is a module of the source directory (dir or file); companions (<stem>_tests, <stem>_gen, ...) are listed explicitly.
lowered names are files of src/lowered without the `.rs` (e.g. cmd_prepare_storage)."""
import os, re, subprocess, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')


def read(p):
    return open(p, encoding='utf8', newline='').read()


def write(p, t):
    open(p, 'w', encoding='utf8', newline='').write(t)


def drop_mod_lines(text, names):
    lines = text.split('\n')
    out = []
    for line in lines:
        s = line.strip()
        hit = False
        for n in names:
            if re.match(r'^(pub(\([a-z]+\))?\s+)?mod %s;$' % re.escape(n), s) or re.match(r'^(pub(\([a-z]+\))?\s+)?use %s::(\*|\{[^}]*\});$' % re.escape(n), s):
                hit = True
                break
        if hit:
            if out and re.match(r'^#\[cfg\(', out[-1].strip()):
                out.pop()
            continue
        out.append(line)
    return '\n'.join(out)


def main():
    frm, new, desc, mode, stems = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], [s for s in sys.argv[5].split(',') if s]
    lowered = [s for s in sys.argv[6].split(',') if s] if len(sys.argv) > 6 else []
    fname, nname = 's3lite-' + frm, 's3lite-' + new
    fid, nid = fname.replace('-', '_'), nname.replace('-', '_')
    fdir, ndir = REPO + '/crates/' + fname, REPO + '/crates/' + nname
    os.makedirs(ndir + '/src', exist_ok=True)
    lib = read(fdir + '/src/lib.rs')
    for st in stems:
        src = fdir + '/src/' + st
        dst = ndir + '/src/' + st
        moved = False
        if os.path.isdir(src):
            subprocess.check_call(['git', 'mv', src, dst], cwd=REPO)
            moved = True
        if os.path.exists(src + '.rs'):
            subprocess.check_call(['git', 'mv', src + '.rs', dst + '.rs'], cwd=REPO)
            moved = True
        if not moved:
            print('NOT FOUND', st)
    lib = drop_mod_lines(lib, stems)
    # lowered parts
    lowmods = []
    if lowered:
        os.makedirs(ndir + '/src/lowered', exist_ok=True)
        lm = read(fdir + '/src/lowered/mod.rs')
        newlow = ['// The lowered parts of the stems that live in this crate.']
        for ln in lowered:
            subprocess.check_call(['git', 'mv', fdir + '/src/lowered/' + ln + '.rs', ndir + '/src/lowered/' + ln + '.rs'], cwd=REPO)
            for m in re.finditer(r'^((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?mod %s;\n(?:(?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?use %s::\*;\n)?)' % (re.escape(ln), re.escape(ln)), lm, re.M):
                newlow.append(m.group(1).rstrip('\n'))
        lm2 = drop_mod_lines(lm, lowered)
        write(fdir + '/src/lowered/mod.rs', lm2)
        write(ndir + '/src/lowered/mod.rs', '\n'.join(newlow) + '\n')
        lowmods = ['pub(crate) mod lowered;\npub use lowered::*;']
    # header: everything before the first `pub mod <stem>;`
    m = re.search(r'^pub mod \w+;', lib, re.M)
    header = lib[: m.start()]
    # the new lib.rs
    hd = header
    hd = re.sub(r'^//! [^\n]*\n', '', hd, count=1)
    title = '//! %s (rank R7): %s\n' % (nname, desc)
    if mode == 'above':
        link = 'pub use %s::*;\n' % fid
    else:
        link = ''
    mods = ''.join('pub mod %s;\npub use %s::*;\n' % (s, s) for s in stems if not s.endswith('_tests') and not s.endswith('_gen_tests') and os.path.exists(ndir + '/src/' + s + '.rs') or os.path.isdir(ndir + '/src/' + s))
    # companions that are plain files (xxx_tests.rs / xxx_gen.rs) were declared in the old lib the same way: mirror the old lines
    old_lines = {}
    for s in stems:
        for pat in (r'^((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?mod %s;\n)', r'^((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?use %s::[^\n]*;\n)'):
            pass
    orig = read(fdir + '/src/lib.rs')
    body = ''
    for s in stems:
        mm = re.search(r'^((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?mod %s;\n)((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?use %s::[^\n]*;\n)?' % (re.escape(s), re.escape(s)), orig, re.M)
        if mm:
            body += mm.group(0)
        else:
            body += 'pub mod %s;\npub use %s::*;\n' % (s, s)
    newlib = title + hd + link + body + '\n'.join(lowmods) + '\n'
    # a header line `pub(crate) mod cmd` stays pub(crate)
    write(ndir + '/src/lib.rs', newlib)
    # link in the from crate
    if mode == 'below':
        lib = lib.replace('pub(crate) mod prelude {', 'pub use %s::*;\npub(crate) mod prelude {' % nid, 1)
    write(fdir + '/src/lib.rs', lib)
    # Cargo.toml of the new crate
    ft = read(fdir + '/Cargo.toml')
    nt = ft.replace('name = "%s"' % fname, 'name = "%s"' % nname)
    nt = re.sub(r'description = "[^"]*"', 'description = "%s"' % desc, nt, count=1)
    if mode == 'above':
        nt = nt.replace('[dependencies]\n', '[dependencies]\n%s = { path = "../%s" }\n' % (fname, fname), 1)
    write(ndir + '/Cargo.toml', nt)
    if mode == 'below':
        ft = ft.replace('[dependencies]\n', '[dependencies]\n%s = { path = "../%s" }\n' % (nname, nname), 1)
        write(fdir + '/Cargo.toml', ft)
    else:
        cons = os.environ.get('CONSUMER')
        if cons:
            cname = 's3lite-' + cons
            cp = REPO + '/crates/' + cname + '/Cargo.toml'
            ct = read(cp)
            ct = ct.replace('[dependencies]\n', '[dependencies]\n%s = { path = "../%s" }\n' % (nname, nname), 1)
            write(cp, ct)
            lp = REPO + '/crates/' + cname + '/src/lib.rs'
            lt = read(lp)
            lt = lt.replace('pub(crate) mod prelude {', 'pub use %s::*;\npub(crate) mod prelude {' % nid, 1)
            write(lp, lt)
        else:
            sp = REPO + '/crates/s3lite-services/Cargo.toml'
            st = read(sp)
            st = st.replace('%s = { path = "../%s" }\n' % (fname, fname), '%s = { path = "../%s" }\n%s = { path = "../%s" }\n' % (fname, fname, nname, nname), 1)
            write(sp, st)
            lp = REPO + '/crates/s3lite-services/src/lib.rs'
            lt = read(lp)
            lt = lt.replace('    pub use %s::*;\n' % fid, '    pub use %s::*;\n    pub use %s::*;\n' % (fid, nid), 1)
            write(lp, lt)
    print('split', fname, '->', nname, mode, len(stems), 'stems', len(lowered), 'lowered')


main()
