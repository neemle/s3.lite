"""Builds scripts/msgp_model.json (the input of scripts/msgp_gen.py) from a checkout of the reference sources and the Rust tree.

Needs the reference sources (not part of this repository): the declarations of the types of every
generated codec give the wire keys, their order, the `msg:"name,omitempty,allownil"` tags and the `//msgp:tuple` types. The
Rust side comes from the tree: the `impl <Type> { .. }` of the current `*_gen.rs` files says which file hosts the codec
of a type, and the struct declaration of the crate gives field names and types (matched to the source names ignoring case
and underscores; EXCEPTIONS lists the fields whose Rust name is not a respelling of the source name).
Run it only when a source type or a Rust field changed; the result is reviewed and committed like any source.
"""
import os
import re
import sys

NORM = re.compile(r'[^a-z0-9]')

# Fields that never travel (function values) and generated files that are written by hand as a whole (they carry
# their own primitives): neither is part of the model.
UNSERIALIZED = re.compile(r'^func\(')
HAND_FILES = ('crates/s3lite-grid/src/internal/grid/msg_gen.rs', 'crates/s3lite-grid/src/internal/grid/msg_gen/mod.rs')

# types whose codec the tree has no `impl` of yet (so the file cannot be found by it)
HOST_HINTS = {'rebalanceMetrics': 'crates/s3lite-services/src/cmd/erasure_server_pool_rebalance_gen.rs'}

# imports the generated file needs where they differ from what the previous hand written file imported
USES = {'xl_storage_format_v1_gen.rs': ['use super::*;']}

# Rust types the generated file cannot name by their short name (the module of the same name shadows them)
RUST_PATHS = {'Metacache': 'crate::cmd::metacache::Metacache'}

# extra generated files that host the codecs of the types of a source file next to the file the name suggests
EXTRA_INTO = {
    'last-minute_gen.go': 'storage_datatypes_gen.rs',
    'batch-job-common-types_gen.go': 'batch_handlers_gen.rs',
    'datatypes_gen.go': 'bucket_replication_utils_gen.rs',
}


def norm(name):
    return NORM.sub('', name.lower())


class GoField:
    def __init__(self, name, typ, tag):
        self.name, self.typ = name, typ
        self.msg, self.omitempty, self.allownil, self.skip, self.nested = None, False, False, False, None
        match = re.search(r'msg:"([^"]*)"', tag or '')
        if match:
            parts = match.group(1).split(',')
            if parts[0] == '-':
                self.skip = True
            elif parts[0]:
                self.msg = parts[0]
            self.omitempty = 'omitempty' in parts[1:]
            self.allownil = 'allownil' in parts[1:]
        if self.msg is None:
            self.msg = self.name


class GoType:
    def __init__(self, name, kind, fields=None, under=None, tuple_mode=False, unexported=False):
        self.name, self.kind, self.fields, self.under = name, kind, fields or [], under
        self.tuple_mode, self.unexported = tuple_mode, unexported


def parse_struct_fields(body):
    """Fields of a source struct body; an anonymous struct field keeps its own fields in `nested`."""
    fields, lines, index = [], body.split('\n'), 0
    while index < len(lines):
        line = lines[index]
        index += 1
        line = line.split('//')[0] if '`' not in line.split('//')[0] else line
        line = line.strip()
        if not line:
            continue
        if line.endswith('{') or re.search(r'struct\s*\{\s*$', line):
            depth, inner = 1, []
            while index < len(lines) and depth:
                depth += lines[index].count('{') - lines[index].count('}')
                inner.append(lines[index])
                index += 1
            closing = inner.pop() if inner else ''
            tag_match = re.search(r'`([^`]*)`', closing)
            field = GoField(line.split()[0], 'struct{}', tag_match.group(1) if tag_match else '')
            field.nested = parse_struct_fields('\n'.join(inner))
            fields.append(field)
            continue
        tag = ''
        tag_match = re.search(r'`([^`]*)`', line)
        if tag_match:
            tag = tag_match.group(1)
            line = line[:tag_match.start()].strip()
        match = re.match(r'^([A-Za-z_][\w]*(?:\s*,\s*[A-Za-z_]\w*)*)\s+(.+)$', line)
        if not match:
            embedded = re.match(r'^\*?(?:\w+\.)?(\w+)$', line)
            fields.append(GoField(embedded.group(1), line, tag) if embedded else GoField('?' + line, '?', tag))
            continue
        for name in [part.strip() for part in match.group(1).split(',')]:
            fields.append(GoField(name, match.group(2).strip(), tag))
    return fields


def parse_go_types(path):
    """Top-level type declarations of one source file: {name: GoType}, plus the source text."""
    source = open(path, encoding='utf8').read()
    tuples = set(re.findall(r'//msgp:tuple\s+(\w+)', source))
    unexported = bool(re.search(r'go:generate msgp[^\n]*-unexported', source))
    types = {}
    for match in re.finditer(r'^type (\w+) struct \{\n(.*?)\n\}', source, re.S | re.M):
        types[match.group(1)] = GoType(match.group(1), 'struct', parse_struct_fields(match.group(2)), tuple_mode=match.group(1) in tuples, unexported=unexported)
    for match in re.finditer(r'^type (\w+) struct\{\}', source, re.M):
        types[match.group(1)] = GoType(match.group(1), 'struct', [], tuple_mode=match.group(1) in tuples)
    for match in re.finditer(r'^type (\w+) ([^\n]+)$', source, re.M):
        name, under = match.group(1), match.group(2).split('//')[0].strip()
        if name in types or under.startswith(('struct', 'interface', 'func')):
            continue
        if under.startswith('[]'):
            kind = 'slice'
        elif under.startswith('map['):
            kind = 'map'
        elif re.match(r'^(u?int\d*|string|bool|float\d+|byte|time\.Duration)$', under):
            kind = 'scalar'
        else:
            kind = 'other'
        types[name] = GoType(name, kind, under=under)
    return types, source


def go_codec_keys(source, name):
    """Wire keys (map mode) or the field count (tuple mode) of the reference MarshalMsg of a type: the generated codec,
    not the declaration, is the wire truth (a field added to the declaration later is not on the wire)."""
    pattern = r'func \(z \*?%s\) MarshalMsg\(b \[\]byte\) \(o \[\]byte, err error\) \{\n(.*?)\n\}\n' % re.escape(name)
    match = re.search(pattern, source, re.S)
    body = match.group(1) if match else ''
    size = re.search(r'array header, size (\d+)', body)
    if size:
        return int(size.group(1))
    return re.findall(r'// string "([^"]+)"', body)


def gen_type_names(path):
    source = open(path, encoding='utf8').read()
    names = []
    for match in re.finditer(r'func \(z \*?(\w+)\) MarshalMsg\(b \[\]byte\)', source):
        if match.group(1) not in names:
            names.append(match.group(1))
    return names


class RustTree:
    """Hosts of the current generated files and the type declarations of a crate."""

    def __init__(self, root):
        self.root = root
        self.hosts, self.crates, self.generated = {}, {}, []
        for directory, _, files in os.walk(os.path.join(root, 'crates')):
            for name in files:
                if name.endswith('_gen.rs'):
                    self.generated.append(self.relative(os.path.join(directory, name)))
                    self.scan_host(os.path.join(directory, name))

    @staticmethod
    def hosts_by_hint(name):
        return [HOST_HINTS[name]] if name in HOST_HINTS else []

    def relative(self, path):
        return os.path.relpath(path, self.root).replace(os.sep, '/')

    def scan_host(self, path):
        text = open(path, encoding='utf8').read().replace('\r\n', '\n')
        for match in re.finditer(r'^impl (?:[\w:]+::)?(\w+) \{', text, re.M):
            self.hosts.setdefault(norm(match.group(1)), []).append(self.relative(path))
        for match in re.finditer(r'^\w+!\((\w+)_marshal_msg, ', text, re.M):
            self.hosts.setdefault(norm(match.group(1)), []).append(self.relative(path))
        for match in re.finditer(r'^\w+!\((\w+)\);', text, re.M):
            self.hosts.setdefault(norm(match.group(1)), []).append(self.relative(path))
        for match in re.finditer(r'^(?:pub )?fn (\w+)_marshal_msg\(', text, re.M):
            self.hosts.setdefault(norm(match.group(1)), []).append(self.relative(path))

    def crate_index(self, crate):
        if crate in self.crates:
            return self.crates[crate]
        index = {}
        base = os.path.join(self.root, crate, 'src')
        for directory, _, files in os.walk(base):
            for name in sorted(files):
                if name.endswith('.rs'):
                    self.scan_types(os.path.join(directory, name), index)
        self.crates[crate] = index
        return index

    @staticmethod
    def scan_types(path, index):
        text = open(path, encoding='utf8').read().replace('\r\n', '\n')
        for match in re.finditer(r'pub(?:\([a-z]+\))? struct (\w+)(?:<[^>]*>)?\s*\{\n(.*?)\n\}', text, re.S):
            fields = {}
            for line in match.group(2).split('\n'):
                code = line.split('//')[0].strip()
                field = re.match(r'^pub(?:\([a-z]+\))? (\w+):\s*(.+?),?$', code)
                if field:
                    fields[field.group(1)] = field.group(2).rstrip(',')
            index.setdefault(match.group(1), {'kind': 'struct', 'fields': fields})
        for match in re.finditer(r'pub(?:\([a-z]+\))? struct (\w+)(?:;|\s*\{\s*\})', text):
            index.setdefault(match.group(1), {'kind': 'struct', 'fields': {}})
        for match in re.finditer(r'pub(?:\([a-z]+\))? struct (\w+)\(pub(?:\([a-z]+\))? ([^)]+)\);', text):
            if index.get(match.group(1), {'kind': 'alias'})['kind'] in ('alias', 'enum'):
                index[match.group(1)] = {'kind': 'newtype', 'inner': match.group(2)}
        for match in re.finditer(r'pub(?:\([a-z]+\))? type (\w+) = ([^;]+);', text):
            index.setdefault(match.group(1), {'kind': 'alias', 'inner': match.group(2)})
        for match in re.finditer(r'pub(?:\([a-z]+\))? enum (\w+)', text):
            index.setdefault(match.group(1), {'kind': 'enum'})


def uses_of(path):
    text = open(path, encoding='utf8').read().replace('\r\n', '\n')
    head = text.split('// =====')[0]
    return [line for line in head.split('\n') if re.match(r'^use .*;$', line) and 'indexmap::IndexMap' not in line]


def identifiers(text):
    return set(re.findall(r'[A-Za-z_]\w*', text))


def sole_unmatched(go_type, rust):
    """The Rust field of the one source field that no Rust field is a respelling of, when exactly one of each is left over (the
    Rust name is a rename of the source name)."""
    rust_norms = {norm(name) for name in rust['fields']}
    go_left = [field for field in go_type.fields if not field.skip and not UNSERIALIZED.match(field.typ) and norm(field.name) not in rust_norms]
    go_norms = {norm(field.name) for field in go_type.fields}
    rust_left = [name for name in rust['fields'] if norm(name) not in go_norms]
    return rust_left[0] if len(go_left) == 1 and len(rust_left) == 1 else None


def bind_struct(go_type, rust_name, rust, index):
    """Model of a struct type; raises ValueError with the reason when a field has no Rust counterpart."""
    by_norm = {norm(name): name for name in rust['fields']}
    fields, extra = [], []
    for field in go_type.fields:
        if field.name.startswith('?'):
            raise ValueError('unparsed/embedded Go field %s' % field.name[1:])
        if field.skip or UNSERIALIZED.match(field.typ) or not (field.name[0].isupper() or go_type.unexported):
            continue
        rust_field = by_norm.get(norm(field.name)) or sole_unmatched(go_type, rust)
        if rust_field is None or rust_field not in rust['fields']:
            raise ValueError('Rust struct %s has no field %s' % (rust_name, field.name))
        go_field_type = field.typ
        if field.nested is not None:
            # an anonymous struct: its Rust side is a named struct, the codec of which is another type of the model
            go_field_type = rust['fields'][rust_field]
            extra.append(bind_struct(GoType(go_field_type, 'struct', field.nested, unexported=go_type.unexported), go_field_type, index[go_field_type], index)[0])
        fields.append({'wire': field.msg, 'go_name': field.name, 'go_type': go_field_type, 'rust': rust_field,
                       'rust_type': rust['fields'][rust_field], 'omitempty': field.omitempty, 'allownil': field.allownil})
    return {'kind': 'struct', 'go': go_type.name, 'rust': rust_name, 'tuple': go_type.tuple_mode, 'fields': fields}, extra


def bind_type(go_type, rust_name, rust, index):
    """(model spec, specs of the anonymous structs it contains)"""
    if go_type.kind == 'struct':
        if rust['kind'] != 'struct':
            raise ValueError('Rust %s is %s' % (rust_name, rust['kind']))
        return bind_struct(go_type, rust_name, rust, index)
    if rust['kind'] == 'newtype':
        return {'kind': 'scalar', 'go': go_type.name, 'rust': rust_name, 'under': go_type.under, 'rust_inner': rust['inner']}, []
    if rust['kind'] == 'alias':
        return {'kind': 'alias', 'go': go_type.name, 'rust': rust_name, 'under': go_type.under, 'rust_inner': rust['inner']}, []
    raise ValueError('named %s type %s with Rust %s' % (go_type.kind, go_type.under, rust['kind']))


def run(go_src, model_path, dump):
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    import msgp_gen
    tree = RustTree(root)
    model = {}
    gens = sorted(os.path.join(directory, name).replace(os.sep, '/') for directory, _, files in os.walk(go_src) for name in files if name.endswith('_gen.go'))
    for gen_path in gens:
        base = os.path.basename(gen_path)
        names = gen_type_names(gen_path)
        types, source = parse_go_types(gen_path.replace('_gen.go', '.go'))
        sibling_dir = os.path.dirname(gen_path)
        for name in sorted(os.listdir(sibling_dir)):
            if name.endswith('.go') and not name.endswith(('_gen.go', '_test.go')):
                for key, value in parse_go_types(os.path.join(sibling_dir, name))[0].items():
                    types.setdefault(key, value)
        clearomitted = '//msgp:clearomitted' in source
        for name in names:
            hosts = tree.hosts.get(norm(name)) or tree.hosts_by_hint(name)
            if not hosts:
                print('no host file for %s (%s)' % (name, base), file=sys.stderr)
                continue
            host = hosts[0]
            if host in HAND_FILES:
                continue
            entry = model.setdefault(host, {'sources': [], 'uses': USES.get(os.path.basename(host), uses_of(os.path.join(root, host))), 'manual': [], 'types': [], 'go_types': {}, 'rust_types': {}})
            relative_go = 'go-src/' + os.path.relpath(gen_path, go_src).replace(os.sep, '/')
            if re.search(r'^mod tests;', open(os.path.join(root, host), encoding='utf8').read(), re.M):
                entry['test_module'] = True
            if relative_go not in entry['sources']:
                entry['sources'].append(relative_go)
            if name in msgp_gen.SKIP:
                entry['manual'].append([name, msgp_gen.SKIP[name]])
                continue
            go_type = types.get(name)
            if go_type is None:
                entry['manual'].append([name, 'Go declaration not found'])
                continue
            index = tree.crate_index('/'.join(host.split('/')[:2]))
            rust_name = next((key for key in index if norm(key) == norm(name)), None)
            if rust_name is None:
                entry['manual'].append([name, 'no Rust type of that name in the crate'])
                continue
            try:
                spec, extra = bind_type(go_type, rust_name, index[rust_name], index)
            except ValueError as why:
                entry['manual'].append([name, str(why)])
                continue
            if spec['rust'] in RUST_PATHS:
                spec['rust_path'] = RUST_PATHS[spec['rust']]
            if spec['kind'] == 'struct':
                reason = reconcile_with_go_codec(spec, go_codec_keys(open(gen_path, encoding='utf8').read(), name))
                if reason:
                    entry['manual'].append([name, reason])
                    continue
                spec['clearomitted'] = clearomitted
                if not spec['tuple']:
                    del spec['tuple']
                if not clearomitted:
                    del spec['clearomitted']
            for nested in extra:
                nested['clearomitted'] = clearomitted
                entry['types'].append(nested)
                record_named(entry, nested, types, index)
            entry['types'].append(spec)
            record_named(entry, spec, types, index)
    for entry in model.values():
        entry['sources'].sort()
    with open(model_path, 'w', encoding='utf8', newline='\n') as handle:
        handle.write(dump(model))
    print('model: %d files, %d types' % (len(model), sum(len(entry['types']) for entry in model.values())))


def reconcile_with_go_codec(spec, go_keys):
    """Drops declared fields the reference codec does not write (the codec is the wire truth: a field added to the
    declaration after the codec was generated is not on the wire). The source codec inlines the keys of nested structs, so
    only a declared key that appears nowhere in the codec counts as missing. Returns a reason for a tuple mismatch."""
    if isinstance(go_keys, int):
        return None if go_keys == len(spec['fields']) else 'tuple of %d fields in the Go codec, %d declared' % (go_keys, len(spec['fields']))
    if not go_keys and spec['fields']:
        return 'the Go generated codec of the type was not found'
    kept = [field for field in spec['fields'] if field['wire'] in go_keys]
    if len(kept) < len(spec['fields']):
        dropped = [field['wire'] for field in spec['fields'] if field['wire'] not in go_keys]
        print('note: %s: not written by the Go codec, dropped: %s' % (spec['go'], dropped), file=sys.stderr)
        spec['fields'] = kept
    return None


def record_named(entry, spec, go_types, rust_index):
    """Keep what the emitter needs to resolve named types: the source non-struct types and the Rust aliases / newtypes."""
    texts = [spec.get('under', ''), spec.get('rust_inner', '')] + [field['go_type'] + ' ' + field['rust_type'] for field in spec.get('fields', [])]
    pending = set()
    for text in texts:
        pending |= identifiers(text)
    seen = set()
    while pending:
        name = pending.pop()
        if name in seen:
            continue
        seen.add(name)
        go_type = go_types.get(name)
        if go_type is not None and go_type.kind != 'struct':
            entry['go_types'][name] = {'kind': go_type.kind, 'under': go_type.under}
            pending |= identifiers(go_type.under or '')
        known = rust_index.get(name)
        if known is not None and known['kind'] != 'struct':
            entry['rust_types'][name] = {'kind': known['kind'], 'inner': known.get('inner', '')}
            pending |= identifiers(known.get('inner', ''))
    for name in [spec['go']]:
        go_type = go_types.get(name)
        if go_type is not None and go_type.kind != 'struct':
            entry['go_types'][name] = {'kind': go_type.kind, 'under': go_type.under}
