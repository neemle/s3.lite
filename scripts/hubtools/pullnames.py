"""Pull named items out of any of the hub crates into a vocabulary file of the core (created with a `use super::*;` header,
registered in cmd/mod.rs).
usage: pullnames.py <core-file-stem> <crate-short>[,<crate-short>...] <name> [<name> ...]"""
import os, re, subprocess, sys
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
stem, crates, names = sys.argv[1], sys.argv[2].split(','), sys.argv[3:]
dest = REPO + '/crates/s3lite-service-core/src/cmd/' + stem + '.rs'
fresh = not os.path.exists(dest)
if fresh:
    open(dest, 'w', encoding='utf8', newline='').write('//! Vocabulary of the %s context that the core and the crates below it share.\n#![warn(unused_must_use)]\nuse super::*;\n' % stem.replace('_types', '').replace('_', ' '))
    modrs = REPO + '/crates/s3lite-service-core/src/cmd/mod.rs'
    t = open(modrs, encoding='utf8', newline='').read()
    t = t.replace('pub mod heal_types;', 'pub mod heal_types;\npub use heal_types::*;\npub mod %s;\npub use %s::*;' % (stem, stem), 1).replace('pub use heal_types::*;\npub use heal_types::*;', 'pub use heal_types::*;')
    open(modrs, 'w', encoding='utf8', newline='').write(t)
DEFRX = re.compile(r'^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+|unsafe\s+|const\s+)*(?:fn|const|static|struct|enum|type|trait)\s+(\w+)', re.M)
srcfiles = []
for c in crates:
    for root, dirs, files in os.walk(REPO + '/crates/s3lite-' + c + '/src'):
        for f in files:
            if f.endswith('.rs'):
                p = os.path.join(root, f)
                tx = open(p, encoding='utf8', errors='ignore', newline='').read()
                if any(m.group(1) in names for m in DEFRX.finditer(tx)):
                    srcfiles.append(p)
if srcfiles:
    subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'addimports.py'), dest] + srcfiles)
for c in crates:
    r = subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'pullback.py'), REPO + '/crates/s3lite-' + c + '/src', dest] + names, capture_output=True, text=True)
    print(c, r.stdout.strip().replace('\n', ' | ')[-300:], r.stderr.strip()[-300:])
