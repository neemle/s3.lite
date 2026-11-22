"""Generate a null-object implementation of the narrow traits (what a hub answers while it is not configured).
usage: gennull.py <TypeName> <trait-file> <out.rs> <uses-file> <what-text>"""
import os, re, sys

typ, tfile, out, uses_file, what = sys.argv[1:6]
uses = open(uses_file, encoding='utf8').read().rstrip()
t = open(tfile, encoding='utf8').read()
TRAIT = re.compile(r'(#\[async_trait::async_trait\]\s*)?pub trait (\w+):[^{]*\{(.*?)^\}', re.S | re.M)
FN = re.compile(r'(async\s+)?fn\s+(\w+)\s*(<[^>]*>)?\s*\((.*?)\)\s*(->\s*[^;]+)?;', re.S)


def default_for(ret):
    if not ret:
        return '{}'
    r = ret.replace('->', '').strip()
    if r == 'bool':
        return 'false'
    if r == 'String':
        return 'String::new()'
    if r == 'Result<()>':
        return 'Ok(())'
    if r.startswith('Result<'):
        return 'Err(anyhow::anyhow!("%s"))' % what
    if r.startswith('(') and r.endswith(', Result<()>)'):
        return '(Default::default(), Ok(()))'
    if r.startswith('(') and r.endswith(', bool)'):
        return '(Default::default(), false)'
    if r.startswith('Vec<'):
        return 'Vec::new()'
    if r.startswith('Option<'):
        return 'None'
    return 'Default::default()'


o = ['//! The answers of the hub while it is not configured (a deployment without it, a bare test state).', '#![warn(unused_must_use)]', uses, '',
     '/// %s' % what.capitalize() + '.', '#[derive(Debug, Default, Clone, Copy)]', 'pub struct %s;' % typ]
for m in TRAIT.finditer(t):
    is_async = bool(m.group(1))
    o.append('')
    if is_async:
        o.append('#[async_trait::async_trait]')
    o.append('impl %s for %s {' % (m.group(2), typ))
    for fm in FN.finditer(m.group(3)):
        asy, name, gen, args, ret = fm.group(1), fm.group(2), fm.group(3) or '', fm.group(4), (fm.group(5) or '').strip()
        sig = '%sfn %s%s(%s)%s' % ('async ' if asy else '', name, gen, args, (' ' + ret) if ret else '')
        d = default_for(ret)
        if d == '{}':
            o.append('    %s {}' % sig)
        else:
            o.append('    %s {' % sig)
            o.append('        %s' % d)
            o.append('    }')
    o.append('}')
open(out, 'w', encoding='utf8', newline='').write('\n'.join(o) + '\n')
print('null object', typ)
