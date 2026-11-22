"""Generate narrow port traits from the signatures of a hub type.
usage: gentraits.py <sigs.json> <groups.json> <out.rs> <uses-file> [<handle-name>]
groups.json: {"Traits": [["TraitName", "doc line", ["method", ...]], ...]}"""
import json, re, sys

sigs = {s['name']: s for s in json.load(open(sys.argv[1], encoding='utf8'))}
spec = json.load(open(sys.argv[2], encoding='utf8'))
out = sys.argv[3]
uses = open(sys.argv[4], encoding='utf8').read().rstrip()
handle = sys.argv[5] if len(sys.argv) > 5 else None

o = [spec.get('header', '//! Narrow ports of a hub (generated from its signatures).'), '#![warn(unused_must_use)]', uses, '']
names = []
for tname, doc, methods in spec['traits']:
    names.append(tname)
    decl = []
    is_async = False
    for mname in methods:
        s = sigs.get(mname)
        if not s:
            print('MISSING', mname)
            continue
        sig = s['sig']
        sig = re.sub(r'^pub(?:\([a-z]+\))?\s+', '', sig)
        if sig.startswith('async '):
            is_async = True
        sig = sig.replace('self: &Arc<Self>', 'self: Arc<Self>')
        decl.append('    ' + sig.rstrip() + ';')
    o.append('/// ' + doc)
    if is_async:
        o.append('#[async_trait::async_trait]')
    o.append('pub trait %s: Send + Sync {' % tname)
    o.extend(decl)
    o.append('}')
    o.append('')
if handle:
    bound = ' + '.join(names + spec.get('extra_supertraits', []))
    o.append('/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.')
    o.append('pub trait %s: %s + Send + Sync {}' % (handle, bound))
    o.append('')
    o.append('impl<T: %s + Send + Sync> %s for T {}' % (bound, handle))
open(out, 'w', encoding='utf8', newline='').write('\n'.join(o) + '\n')
print(len(names), 'traits ->', out)
