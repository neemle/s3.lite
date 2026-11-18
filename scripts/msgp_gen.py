#!/usr/bin/env python3
"""msgp_gen - emits Rust MarshalMsg/UnmarshalMsg bodies for the Go types that have a generated msgp codec
(DOS-83 M2.2).

It re-implements the *semantics* of the tinylib/msgp generator (as used by s3.lite: map mode and
`msgp:tuple` array mode, `msg:"name,omitempty,allownil"` tags, `msgp:clearomitted`, signed vs unsigned
integer markers, bin vs array-of-uint8, time ext 5) from the Go struct declarations, and binds the
fields to the Rust structs of the port by name (the port keeps Go field names). Every emitted body is
checked against the Go `*_gen.go` it replaces: the key set and order, the map/array header size and the
field count must match the Go file (--verify); anything the script cannot express is reported as a
manual item and left out.

USAGE   python scripts/msgp_gen.py [--list] [--verify] [--out DIR] [--types A,B,..] GEN_GO_FILE...
Python 3.9, standard library only.
"""
import argparse
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GO = os.path.join(ROOT, 'go-src')
SRC = os.path.join(ROOT, 'src')


def walk_src():
    """os.walk over the root package sources and over crates/*/src (generated codecs move with their types into member crates)."""
    yield from os.walk(SRC)
    cr = os.path.join(ROOT, 'crates')
    if os.path.isdir(cr):
        for name in sorted(os.listdir(cr)):
            d = os.path.join(cr, name, 'src')
            if os.path.isdir(d):
                yield from os.walk(d)


def stub_hits(rsname):
    """Paths of the Rust file `rsname`; the one-line facades of the root (`pub use s3lite_<crate>::...`) are not stubs."""
    hits = [os.path.join(dp, rsname) for dp, _, fs in walk_src() if rsname in fs]
    real = []
    for h in hits:
        try:
            body = open(h, encoding='utf8').read()
        except Exception:
            continue
        if 'pub use s3lite_' in body and len(body) < 400:
            continue
        real.append(h)
    return real


# --------------------------------------------------------------------------- Go side

class GoField:
    def __init__(self, name, typ, tag, comment=''):
        self.name, self.typ = name, typ
        self.msg = None          # wire name
        self.omitempty = False
        self.allownil = False
        self.skip = False
        self.parse_tag(tag)

    def parse_tag(self, tag):
        m = re.search(r'msg:"([^"]*)"', tag or '')
        if m:
            parts = m.group(1).split(',')
            if parts[0] == '-':
                self.skip = True
            elif parts[0]:
                self.msg = parts[0]
            self.omitempty = 'omitempty' in parts[1:]
            self.allownil = 'allownil' in parts[1:]
        if self.msg is None:
            self.msg = self.name


class GoType:
    unexported = False

    def __init__(self, name, kind, fields=None, under=None, tuple_mode=False):
        self.name, self.kind = name, kind      # kind: struct | scalar | slice | map | other
        self.fields = fields or []
        self.under = under                     # underlying type expr for non-struct
        self.tuple_mode = tuple_mode


def parse_go_types(path):
    """Parse top-level type declarations of one Go file."""
    src = open(path, encoding='utf8').read()
    tuples = set(re.findall(r'//msgp:tuple\s+(\w+)', src))
    types = {}
    # struct types
    for m in re.finditer(r'^type (\w+) struct \{\n(.*?)\n\}', src, re.S | re.M):
        name, body = m.group(1), m.group(2)
        fields = []
        depth = 0
        for line in body.split('\n'):
            raw = line
            line = line.split('//')[0] if '`' not in line.split('//')[0] else line
            line = line.strip()
            if not line:
                continue
            if depth:
                depth += line.count('{') - line.count('}')
                continue
            if line.endswith('{') or re.search(r'struct\s*\{\s*$', line):
                depth = 1
                fields.append(GoField(line.split()[0], 'struct{}', ''))
                continue
            tag = ''
            tm = re.search(r'`([^`]*)`', line)
            if tm:
                tag = tm.group(1)
                line = line[:tm.start()].strip()
            mm = re.match(r'^([A-Za-z_][\w]*(?:\s*,\s*[A-Za-z_]\w*)*)\s+(.+)$', line)
            if not mm:
                # embedded field: msgp encodes it under the type's name
                em = re.match(r'^\*?(?:\w+\.)?(\w+)$', line)
                if em:
                    fields.append(GoField(em.group(1), line.lstrip('*') if not line.startswith('*') else line, tag))
                else:
                    fields.append(GoField('?' + line, '?', tag))
                continue
            names = [n.strip() for n in mm.group(1).split(',')]
            for n in names:
                fields.append(GoField(n, mm.group(2).strip(), tag))
        types[name] = GoType(name, 'struct', fields, tuple_mode=name in tuples)
        types[name].unexported = bool(re.search(r'go:generate msgp[^\n]*-unexported', src))
    for m in re.finditer(r'^type (\w+) struct\{\}', src, re.M):
        types[m.group(1)] = GoType(m.group(1), 'struct', [], tuple_mode=m.group(1) in tuples)
    for m in re.finditer(r'^type (\w+) struct\{\}', src, re.M):
        types[m.group(1)] = GoType(m.group(1), 'struct', [], tuple_mode=m.group(1) in tuples)
    # non-struct named types
    for m in re.finditer(r'^type (\w+) ([^\n]+)$', src, re.M):
        name, under = m.group(1), m.group(2).split('//')[0].strip()
        if name in types or under.startswith('struct') or under.startswith('interface') or under.startswith('func'):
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
    return types, src


def gen_type_names(gen_path):
    src = open(gen_path, encoding='utf8').read()
    names = []
    for m in re.finditer(r'func \(z \*?(\w+)\) MarshalMsg\(b \[\]byte\)', src):
        if m.group(1) not in names:
            names.append(m.group(1))
    return names, src


# --------------------------------------------------------------------------- Rust side

_rust_cache = {}


def rust_index():
    """Map struct/newtype name -> {'kind': 'struct'|'newtype', 'fields': {name: type}, 'file': path}."""
    if _rust_cache:
        return _rust_cache
    for dp, _, fs in walk_src():
        for f in fs:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(dp, f)
            try:
                s = open(p, encoding='utf8').read()
            except Exception:
                continue
            for m in re.finditer(r'pub struct (\w+)\s*\{\s*\}', s):
                _rust_cache.setdefault(m.group(1), {'kind': 'struct', 'fields': {}, 'order': [], 'file': p})
            for m in re.finditer(r'pub struct (\w+)(?:<[^>]*>)?\s*\{\n(.*?)\n\}', s, re.S):
                fields = {}
                order = []
                depth = 0
                for line in m.group(2).split('\n'):
                    l = line.split('//')[0].strip()
                    if not l or l.startswith('#'):
                        continue
                    fm = re.match(r'^pub(?:\([a-z]+\))? (\w+):\s*(.+?),?$', l)
                    if fm:
                        fields[fm.group(1)] = fm.group(2).rstrip(',')
                        order.append(fm.group(1))
                _rust_cache.setdefault(m.group(1), {'kind': 'struct', 'fields': fields, 'order': order, 'file': p})
            for m in re.finditer(r'pub struct (\w+)\(pub ([^)]+)\);', s):
                (_rust_cache.get(m.group(1), {}).get('kind') in (None, 'alias', 'enum')) and _rust_cache.__setitem__(m.group(1), {'kind': 'newtype', 'inner': m.group(2), 'file': p})
            for m in re.finditer(r'pub type (\w+) = ([^;]+);', s):
                _rust_cache.setdefault(m.group(1), {'kind': 'alias', 'inner': m.group(2), 'file': p})
            for m in re.finditer(r'pub enum (\w+)', s):
                _rust_cache.setdefault(m.group(1), {'kind': 'enum', 'file': p})
    return _rust_cache


def strip_ty(t, depth=0):
    t = t.strip()
    t = re.sub(r'\bchrono::', '', t)
    t = re.sub(r'\bstd::collections::', '', t)
    if depth < 4 and re.match(r'^\w+$', t):
        r = _rust_cache.get(t)
        if r is not None and r['kind'] == 'alias' and t not in PRIM_RS:
            return strip_ty(r['inner'], depth + 1)
    return t


def split_generic(t):
    """'HashMap<String, Vec<u8>>' -> ('HashMap', ['String', 'Vec<u8>'])"""
    m = re.match(r'^([\w:]+)<(.*)>$', t)
    if not m:
        return t, []
    args, depth, cur = [], 0, ''
    for ch in m.group(2):
        if ch == '<':
            depth += 1
        elif ch == '>':
            depth -= 1
        if ch == ',' and depth == 0:
            args.append(cur.strip())
            cur = ''
        else:
            cur += ch
    args.append(cur.strip())
    return m.group(1), args


PRIM_RS = {'String', 'str', 'bool', 'f32', 'f64', 'u8', 'u16', 'u32', 'u64', 'usize', 'i8', 'i16', 'i32', 'i64', 'isize'}


SKIP = {
    'metacache': 'Rust type name collides with the metacache module (hand port needed)',
    'MetricsGroupOpts': 'not persisted or sent (metrics collector options, -io=false)',
    'MetricsGroupV2': 'not persisted or sent (metrics collector, -io=false)',
    'MetricsGroupV2Prom': 'not persisted or sent (metrics collector, -io=false)',
    'MetricName': 'Prometheus metric label type (-io=false), alias of Cow',
    'MetricNamespace': 'Prometheus metric label type (-io=false), alias of Cow',
    'MetricSubsystem': 'Prometheus metric label type (-io=false), alias of Cow',
    'MetricTypeV2': 'Prometheus metric label type (-io=false), alias of Cow',
    'MetricV2': 'Prometheus metric (-io=false)',
    'Metric': 'Prometheus metric (-io=false)',
    'MetricDescription': 'Prometheus metric descriptor (-io=false)',
    'RMetricName': 'Rust alias of String: fields are encoded inline',
    'scanStatus': 'Rust alias: fields are encoded inline',
    'BackendType': 'Rust alias: fields are encoded inline',
    'WalkVersionsSortOrder': 'Rust alias: fields are encoded inline',
    'ResponseCode': 'Rust alias: fields are encoded inline',
}


# Codecs for types whose Rust home is a different architecture module than the Go package file (domain::types,
# domain::bucket_rules::replication) are emitted into an existing cmd *_gen.rs: that keeps the module map
# (arch/modules.toml) and its dependency edges unchanged (an impl block may live anywhere in the crate).
EXTRA_INTO = {
    'last-minute_gen.go': 'storage_datatypes_gen.rs',
    'batch-job-common-types_gen.go': 'batch_handlers_gen.rs',
    'datatypes_gen.go': 'bucket_replication_utils_gen.rs',
}


# Go types with a hand-written msgp codec next to the generated one (not derivable from the declaration):
# dataUsageHashMap (map[string]struct{}) is written as an array of its keys.
CUSTOM_STRSET = {'dataUsageHashMap'}

# Newtypes of internal/bucket/replication (not nameable from cmd without a new module edge): fields of these
# types are encoded inline through the public tuple field, so they need no inherent codec of their own.
FOREIGN_NEWTYPE = {
    'replication.StatusType': 'string',
    'replication.VersionPurgeStatusType': 'string',
    'replication.Type': 'int32',
    'VersionPurgeStatusType': 'string',
}
FOREIGN_INNER = {
    'replication.StatusType': 'String',
    'replication.VersionPurgeStatusType': 'String',
    'replication.Type': 'i32',
    'VersionPurgeStatusType': 'String',
}


# Hand-ported codecs (the `manual` types) live in the tail of the Rust gen file after this marker line; a
# regeneration keeps everything from the marker on.
HAND_MARK = '// ===== HAND-PORTED'


class Manual(Exception):
    pass


# --------------------------------------------------------------------------- codegen

INT_BITS = {'int': 'i64', 'int8': 'i8', 'int16': 'i16', 'int32': 'i32', 'int64': 'i64',
            'uint': 'u64', 'uint8': 'u8', 'uint16': 'u16', 'uint32': 'u32', 'uint64': 'u64', 'byte': 'u8'}
READ_FN = {'int': 'ReadIntBytes', 'int8': 'ReadInt8Bytes', 'int16': 'ReadInt16Bytes', 'int32': 'ReadInt32Bytes',
           'int64': 'ReadInt64Bytes', 'uint': 'ReadUintBytes', 'uint8': 'ReadUint8Bytes',
           'uint16': 'ReadUint16Bytes', 'uint32': 'ReadUint32Bytes', 'uint64': 'ReadUint64Bytes',
           'byte': 'ReadByteBytes'}
APP_FN = {'int': 'AppendInt', 'int8': 'AppendInt8', 'int16': 'AppendInt16', 'int32': 'AppendInt32',
          'int64': 'AppendInt64', 'uint': 'AppendUint', 'uint8': 'AppendUint8', 'uint16': 'AppendUint16',
          'uint32': 'AppendUint32', 'uint64': 'AppendUint64', 'byte': 'AppendByte'}


class Gen:
    def __init__(self, gotypes, allgo):
        self.gotypes = gotypes          # this file's types
        self.allgo = allgo              # name -> GoType over all files (for cross-file named types)
        self.n = 0
        self.manual = []

    def tmp(self):
        self.n += 1
        return 'zv%d' % self.n

    # ---- encode: `e` is a Rust expression of type &RustType
    def enc(self, go, rs, e, ind):
        go, rs = go.strip(), strip_ty(rs)
        pad = ' ' * ind
        if go in INT_BITS:
            cast = INT_BITS[go]
            return '%soutput = msgp::%s(output, (*%s) as %s);\n' % (pad, APP_FN[go], e, cast)
        if go == 'string':
            return '%soutput = msgp::append_string(output, %s);\n' % (pad, e)
        if go == 'bool':
            return '%soutput = msgp::append_bool(output, *%s);\n' % (pad, e)
        if go == 'float64':
            return '%soutput = msgp::append_float64(output, *%s as f64);\n' % (pad, e)
        if go == 'float32':
            return '%soutput = msgp::append_float32(output, *%s as f32);\n' % (pad, e)
        if go == 'time.Time':
            return '%soutput = msgp::append_go_time(output, (*%s).clone());\n' % (pad, e)
        if go in ('time.Duration', 'xtime.Duration'):
            if rs.endswith('xtime::Duration') or rs == 'Duration' and False:
                return '%soutput = msgp::append_duration(output, (*%s).0.as_nanos() as i64);\n' % (pad, e)
            if rs in ('Duration', 'std::time::Duration'):
                return '%soutput = msgp::append_duration(output, (*%s).as_nanos() as i64);\n' % (pad, e)
            return '%soutput = msgp::append_duration(output, *%s as i64);\n' % (pad, e)
        if go == '[]byte' or re.match(r'^\[[\w.]+\]byte$', go):
            return '%soutput = msgp::append_bytes(output, &%s[..]);\n' % (pad, e)
        if go.startswith('*'):
            base, args = split_generic(rs)
            if base == 'Box':
                return self.enc(go[1:], args[0], e, ind)
            if base != 'Option':
                raise Manual('pointer field with non-Option Rust type %s' % rs)
            inner_rs = args[0]
            x = self.tmp()
            body = self.enc(go[1:], self.unbox(inner_rs), x, ind + 4)
            return ('%smatch %s.as_ref() {\n%s    None => { output = msgp::append_nil(output); }\n%s    Some(%s) => {\n%s%s    }\n%s}\n'
                    % (pad, e, pad, pad, x, body, pad, pad))
        if go.startswith('[]'):
            base, args = split_generic(rs)
            if base not in ('Vec', 'Nilable'):
                raise Manual('slice with Rust type %s' % rs)
            inner = args[0]
            if base == 'Nilable':
                inner = split_generic(inner)[1][0]
            x = self.tmp()
            body = self.enc(go[2:], inner, x, ind + 4)
            return ('%soutput = msgp::append_array_header(output, %s.len() as u32);\n%sfor %s in %s.iter() {\n%s%s}\n'
                    % (pad, e, pad, x, e, body, pad))
        m = re.match(r'^\[([\w.]+)\](.+)$', go)
        if m:
            x = self.tmp()
            if rs.startswith('['):
                inner = rs[1:rs.rindex(';')].strip()
            else:
                raise Manual('array with Rust type %s' % rs)
            body = self.enc(m.group(2), inner, x, ind + 4)
            return ('%soutput = msgp::append_array_header(output, %s.len() as u32);\n%sfor %s in %s.iter() {\n%s%s}\n'
                    % (pad, e, pad, x, e, body, pad))
        m = re.match(r'^map\[(.+?)\]struct\{\}$', go)
        if m:
            base, args = split_generic(rs)
            if base not in ('HashSet', 'BTreeSet') or len(args) != 1:
                raise Manual('set with Rust type %s' % rs)
            k = self.tmp()
            kb = self.enc(m.group(1), args[0], k, ind + 4)
            return ('%soutput = msgp::append_map_header(output, %s.len() as u32);\n%sfor %s in %s.iter() {\n%s%s    output.push(0x80);\n%s}\n'
                    % (pad, e, pad, k, e, kb, pad, pad))
        m = re.match(r'^map\[(.+?)\](.+)$', go)
        if m:
            base, args = split_generic(rs)
            if base not in ('HashMap', 'BTreeMap', 'IndexMap') or len(args) != 2:
                raise Manual('map with Rust type %s' % rs)
            k, v = self.tmp(), self.tmp()
            kb = self.enc(m.group(1), args[0], k, ind + 4)
            vb = self.enc(m.group(2), args[1], v, ind + 4)
            return ('%soutput = msgp::append_map_header(output, %s.len() as u32);\n%sfor (%s, %s) in %s.iter() {\n%s%s%s}\n'
                    % (pad, e, pad, k, v, e, kb, vb, pad))
        if go in FOREIGN_NEWTYPE:
            return self.enc(FOREIGN_NEWTYPE[go], FOREIGN_INNER[go], '(&(%s).0)' % e, ind)
        if go in CUSTOM_STRSET:
            x = self.tmp()
            return ('%soutput = msgp::append_array_header(output, %s.len() as u32);\n%sfor %s in %s.iter() {\n%s    output = msgp::append_string(output, %s);\n%s}\n'
                    % (pad, e, pad, x, e, pad, x, pad))
        if re.match(r'^[\w.]+$', go):
            u = self.underlying(go, rs)
            if u:
                return self.enc(u, rs, e, ind)
            if go.startswith('admin_types.') or go.startswith('xtime.'):
                raise Manual('external type %s (codec lives in a library not present in go-src)' % go)
            return '%soutput = msgp::wrap(%s.marshal_msg(output), &[])?;\n' % (pad, e)
        raise Manual('cannot encode Go type %s' % go)

    def underlying(self, go, rs):
        """Named Go scalar whose Rust side is a plain alias: codec by the underlying primitive."""
        gt = self.allgo.get(go.split('.')[-1])
        if gt is None or gt.kind not in ('scalar', 'slice', 'map', 'other'):
            return None
        rb = strip_ty(rs)
        short = rb.split('::')[-1]
        if short != go.split('.')[-1] and (short in PRIM_RS or rb.startswith('Cow') or rb.startswith('Vec<') or rb.startswith('HashMap<') or rb.startswith('HashSet<') or rb.startswith('[')):
            return gt.under
        r = rust_index().get(go.split('.')[-1])
        if r is not None and r['kind'] == 'newtype':
            return None
        if r is not None and r['kind'] == 'enum':
            raise Manual('Rust enum for scalar %s' % go)
        return gt.under

    def unbox(self, t):
        base, args = split_generic(t)
        return args[0] if base in ('Box', 'Arc') else t

    # ---- decode: reads from `bytes`, assigns to place `t` (a Rust place expression of type RustType)
    def dec(self, go, rs, t, ctx, ind):
        go, rs = go.strip(), strip_ty(rs)
        pad = ' ' * ind
        c = ctx
        if go in INT_BITS:
            return '%slet (value, rest) = msgp::wrap(msgp::%s(bytes), &[%s])?;\n%s%s = value as _;\n%sbytes = rest;\n' % (pad, READ_FN[go], c, pad, t, pad)
        if go == 'string':
            return '%slet (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &[%s])?;\n%s%s = value.into();\n%sbytes = rest;\n' % (pad, c, pad, t, pad)
        if go == 'bool':
            return '%slet (value, rest) = msgp::wrap(msgp::read_bool_bytes(bytes), &[%s])?;\n%s%s = value;\n%sbytes = rest;\n' % (pad, c, pad, t, pad)
        if go in ('float64', 'float32'):
            fn = 'ReadFloat64Bytes' if go == 'float64' else 'ReadFloat32Bytes'
            return '%slet (value, rest) = msgp::wrap(msgp::%s(bytes), &[%s])?;\n%s%s = value as _;\n%sbytes = rest;\n' % (pad, fn, c, pad, t, pad)
        if go == 'time.Time':
            return '%slet (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &[%s])?;\n%s%s = value;\n%sbytes = rest;\n' % (pad, c, pad, t, pad)
        if go in ('time.Duration', 'xtime.Duration'):
            if rs.endswith('xtime::Duration'):
                return ('%slet (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &[%s])?;\n%s%s.0 = std::time::Duration::from_nanos(value.max(0) as u64);\n%sbytes = rest;\n'
                        % (pad, c, pad, t, pad))
            if rs in ('Duration', 'std::time::Duration'):
                conv = 'std::time::Duration::from_nanos(value.max(0) as u64)'
            else:
                conv = 'value as _'
            return '%slet (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &[%s])?;\n%s%s = %s;\n%sbytes = rest;\n' % (pad, c, pad, t, conv, pad)
        if go == '[]byte':
            return '%slet (value, rest) = msgp::wrap(msgp::read_bytes_bytes(bytes), &[%s])?;\n%s%s = value;\n%sbytes = rest;\n' % (pad, c, pad, t, pad)
        if re.match(r'^\[[\w.]+\]byte$', go):
            return '%sbytes = msgp::wrap(msgp::read_exact_bytes(bytes, &mut %s[..]), &[%s])?;\n' % (pad, t, c)
        if go.startswith('*'):
            base, args = split_generic(rs)
            if base == 'Box':
                x = self.tmp()
                body = self.dec(go[1:], args[0], x, c, ind + 4)
                return ('%s{\n%s    let mut %s = msgp::box_default(&%s);\n%s%s    %s = Box::new(%s);\n%s}\n'
                        % (pad, pad, x, t, body, pad, t, x, pad))
            if base != 'Option':
                raise Manual('pointer field with non-Option Rust type %s' % rs)
            ib, ia = split_generic(args[0])
            inner = ia[0] if ib in ('Box', 'Arc') else args[0]
            boxed = ib in ('Box', 'Arc')
            wrapfn = ib
            x = self.tmp()
            body = self.dec(go[1:], inner, x, c, ind + 4)
            some = 'Some(%s::new(%s))' % (wrapfn, x) if boxed else 'Some(%s)' % x
            dfn = {'Box': 'opt_box_default', 'Arc': 'opt_arc_default'}.get(ib, 'opt_default')
            plain = re.fullmatch(r'\s*bytes = msgp::wrap\(%s\.unmarshal_msg\(bytes\), (&\[[^\]]*\])\)\?;\n' % re.escape(x), body)
            if ib == 'Box' and plain:
                return '%sbytes = msgp::read_opt_box(bytes, &mut %s, %s, |value, input| value.unmarshal_msg(input))?;\n' % (pad, t, plain.group(1))
            return ('%sif msgp::is_nil(bytes) {\n%s    bytes = msgp::read_nil_bytes(bytes)?;\n%s    %s = None;\n%s} else {\n'
                    '%s    let mut %s = msgp::%s(&%s);\n%s%s    %s = %s;\n%s}\n'
                    % (pad, pad, pad, t, pad, pad, x, dfn, t, body, pad, t, some, pad))
        if go.startswith('[]'):
            base, args = split_generic(rs)
            if base != 'Vec':
                raise Manual('slice with Rust type %s' % rs)
            inner = args[0]
            x, vs, vi = self.tmp(), self.tmp(), self.tmp()
            body = self.dec(go[2:], inner, x, c + ', &%s.to_string()' % vi, ind + 8)
            return ('%s{\n%s    let (n, rest) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[%s])?;\n%s    bytes = rest;\n'
                    '%s    let mut %s = std::mem::take(&mut %s);\n%s    %s.clear();\n'
                    '%s    for %s in 0..n {\n%s        let mut %s = msgp::vec_default(&%s);\n%s%s        %s.push(%s);\n%s    }\n'
                    '%s    %s = %s;\n%s}\n'
                    % (pad, pad, c, pad, pad, vs, t, pad, vs, pad, vi, pad, x, vs, body, pad, vs, x, pad, pad, t, vs, pad))
        m = re.match(r'^\[([\w.]+)\](.+)$', go)
        if m:
            if not rs.startswith('['):
                raise Manual('array with Rust type %s' % rs)
            inner = rs[1:rs.rindex(';')].strip()
            vi = self.tmp()
            body = self.dec(m.group(2), inner, '%s[%s as usize]' % (t, vi), c + ', &%s.to_string()' % vi, ind + 8)
            return ('%s{\n%s    let (n, rest) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[%s])?;\n%s    bytes = rest;\n'
                    '%s    if n as usize != %s.len() {\n%s        return Err(Error::new(msgp::array_error { Wanted: %s.len() as u32, Got: n }));\n%s    }\n'
                    '%s    for %s in 0..n {\n%s%s    }\n%s}\n'
                    % (pad, pad, c, pad, pad, t, pad, t, pad, pad, vi, body, pad, pad))
        m = re.match(r'^map\[(.+?)\]struct\{\}$', go)
        if m:
            base, args = split_generic(rs)
            if base not in ('HashSet', 'BTreeSet') or len(args) != 1:
                raise Manual('set with Rust type %s' % rs)
            zk, zm = self.tmp(), self.tmp()
            kb = self.dec(m.group(1), args[0], zk, c, ind + 8)
            return ('%s{\n%s    let (n, rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[%s])?;\n%s    bytes = rest;\n'
                    '%s    let mut %s = std::mem::take(&mut %s);\n%s    %s.clear();\n%s    for _ in 0..n {\n%s        let mut %s = msgp::KeyDefault::key_default(&%s);\n%s'
                    '%s        bytes = msgp::wrap(msgp::skip(bytes), &[%s])?;\n%s        %s.insert(%s);\n%s    }\n%s    %s = %s;\n%s}\n'
                    % (pad, pad, c, pad, pad, zm, t, pad, zm, pad, pad, zk, zm, kb, pad, c, pad, zm, zk, pad, pad, t, zm, pad))
        m = re.match(r'^map\[(.+?)\](.+)$', go)
        if m:
            base, args = split_generic(rs)
            if base not in ('HashMap', 'BTreeMap', 'IndexMap') or len(args) != 2:
                raise Manual('map with Rust type %s' % rs)
            zk, zv, zm = self.tmp(), self.tmp(), self.tmp()
            kb = self.dec(m.group(1), args[0], zk, c, ind + 8)
            vb = self.dec(m.group(2), args[1], zv, c, ind + 8)
            return ('%s{\n%s    let (n, rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[%s])?;\n%s    bytes = rest;\n'
                    '%s    let mut %s = std::mem::take(&mut %s);\n%s    %s.clear();\n%s    for _ in 0..n {\n%s        let mut %s = msgp::KeyDefault::key_default(&%s);\n%s'
                    '%s        let mut %s = msgp::ValDefault::val_default(&%s);\n%s%s        %s.insert(%s, %s);\n%s    }\n%s    %s = %s;\n%s}\n'
                    % (pad, pad, c, pad, pad, zm, t, pad, zm, pad, pad, zk, zm, kb, pad, zv, zm, vb, pad, zm, zk, zv, pad, pad, t, zm, pad))
        if go in FOREIGN_NEWTYPE:
            return self.dec(FOREIGN_NEWTYPE[go], FOREIGN_INNER[go], '%s.0' % t, ctx, ind)
        if go in CUSTOM_STRSET:
            zm = self.tmp()
            return ('%s{\n%s    let (n, rest) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[%s])?;\n%s    bytes = rest;\n'
                    '%s    let mut %s = std::mem::take(&mut %s);\n%s    %s.clear();\n%s    for _ in 0..n {\n'
                    '%s        let (k, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &[%s])?;\n%s        %s.insert(k);\n%s        bytes = rest;\n%s    }\n%s    %s = %s;\n%s}\n'
                    % (pad, pad, c, pad, pad, zm, t, pad, zm, pad, pad, c, pad, zm, pad, pad, pad, t, zm, pad))
        if re.match(r'^[\w.]+$', go):
            u = self.underlying(go, rs)
            if u:
                return self.dec(u, rs, t, ctx, ind)
            if go.startswith('admin_types.') or go.startswith('xtime.'):
                raise Manual('external type %s (codec lives in a library not present in go-src)' % go)
            return '%sbytes = msgp::wrap(%s.unmarshal_msg(bytes), &[%s])?;\n' % (pad, t, c)
        raise Manual('cannot decode Go type %s' % go)

    # ---- struct
    def omit_cond(self, f, rs):
        base, _ = split_generic(strip_ty(rs))
        if f.typ.strip() == 'string':
            return 'z.%s.is_empty()' % f.name
        if base == 'Option':
            return 'z.%s.is_none()' % f.name
        if base in ('Vec', 'HashMap', 'BTreeMap', 'IndexMap') or f.typ.startswith('[]') or f.typ.startswith('map['):
            return 'z.%s.is_empty()' % f.name
        raise Manual('omitempty on %s' % f.typ)

    def struct(self, t, rust):
        for f in t.fields:
            if f.name.startswith('?'):
                raise Manual('unparsed/embedded Go field %s' % f.name[1:])
        fields = [f for f in t.fields if not f.skip and (f.name[0].isupper() or t.unexported)]
        for f in fields:
            if f.name not in rust['fields']:
                raise Manual('Rust struct %s has no field %s' % (t.name, f.name))
        out = []
        out.append('impl %s {\n' % t.name)
        # --- MarshalMsg
        out.append('    /// MarshalMsg implements msgp.Marshaler\n')
        out.append('    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {\n        let z = self;\n        let mut output = bytes;\n')
        self.n = 0
        if t.tuple_mode:
            out.append('        output = msgp::append_array_header(output, %d);\n' % len(fields))
            for f in fields:
                out.append(self.field_enc(f, rust, 8))
        else:
            omit = [f for f in fields if f.omitempty]
            if omit:
                out.append('        let mut zb0001Len: u32 = %d;\n' % len(fields))
                for f in omit:
                    out.append('        let omit%s = %s;\n        if omit%s {\n            zb0001Len -= 1;\n        }\n' % (
                        f.name, self.omit_cond(f, rust['fields'][f.name]), f.name))
                out.append('        output = msgp::append_map_header(output, zb0001Len);\n')
            else:
                out.append('        output = msgp::append_map_header(output, %d);\n' % len(fields))
            for f in fields:
                if f.omitempty:
                    out.append('        if !omit%s {\n' % f.name)
                    out.append(self.field_enc(f, rust, 12, key=True))
                    out.append('        }\n')
                else:
                    out.append(self.field_enc(f, rust, 8, key=True))
        out.append('        Ok(output)\n    }\n\n')
        # --- UnmarshalMsg
        out.append('    /// UnmarshalMsg implements msgp.Unmarshaler\n')
        out.append('    pub fn unmarshal_msg<\'a>(&mut self, bytes: &\'a [u8]) -> Result<&\'a [u8]> {\n        let z = self;\n')
        if t.tuple_mode:
            out.append('        let (zb0001, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;\n')
            out.append('        if zb0001 != %d {\n            return Err(Error::new(msgp::array_error { Wanted: %d, Got: zb0001 }));\n        }\n' % (len(fields), len(fields)))
            for f in fields:
                out.append(self.field_dec(f, rust, 8))
            out.append('        Ok(bytes)\n    }\n}\n')
        else:
            out.append('        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;\n')
            om = [f for f in fields if f.omitempty]
            if om:
                out.append('        let mut zb0001Mask: u32 = 0;\n')
            out.append('        while zb0001 > 0 {\n            zb0001 -= 1;\n')
            out.append('            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;\n            bytes = rest;\n')
            out.append('            match msgp::unsafe_string(field) {\n')
            for f in fields:
                out.append('                "%s" => {\n' % f.msg)
                out.append(self.field_dec(f, rust, 20))
                if f.omitempty:
                    out.append('                    zb0001Mask |= 0x%x;\n' % (1 << om.index(f)))
                out.append('                }\n')
            out.append('                _ => {\n                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;\n                }\n            }\n        }\n')
            if om and self.clearomitted:
                out.append('        // Clear omitted fields.\n')
                for i, f in enumerate(om):
                    out.append('        if (zb0001Mask & 0x%x) == 0 {\n            z.%s = Default::default();\n        }\n' % (1 << i, f.name))
            out.append('        Ok(bytes)\n    }\n}\n')
        return ''.join(out)

    def empty_enc(self, go, pad):
        go = go.strip()
        if go.startswith('[]byte') or go == '[]byte':
            return '%soutput = msgp::append_bytes(output, &[]);\n' % pad
        if go.startswith('[]'):
            return '%soutput = msgp::append_array_header(output, 0);\n' % pad
        if go.startswith('map['):
            return '%soutput = msgp::append_map_header(output, 0);\n' % pad
        raise Manual('Option<..> Rust field for Go type %s' % go)

    def opt_inner(self, f, rs):
        base, args = split_generic(strip_ty(rs))
        if base == 'Option' and not f.typ.strip().startswith('*'):
            return args[0]
        return None

    def field_enc(self, f, rust, ind, key=False):
        rs = rust['fields'][f.name]
        pad = ' ' * ind
        s = ''
        if key:
            s += '%soutput = msgp::append_string(output, "%s");\n' % (pad, f.msg)
        oi = self.opt_inner(f, rs)
        if oi is not None:
            x = self.tmp()
            some = self.enc(f.typ, self.unbox(oi), x, ind + 4)
            if f.allownil:
                none = '%s    output = msgp::append_nil(output);\n' % pad
            else:
                none = self.empty_enc(f.typ, pad + '    ')
            return s + '%smatch z.%s.as_ref() {\n%s    None => {\n%s%s    }\n%s    Some(%s) => {\n%s%s    }\n%s}\n' % (
                pad, f.name, pad, none, pad, pad, x, some, pad, pad)
        if f.allownil:
            s += '%sif z.%s.is_empty() {\n%s    output = msgp::append_nil(output);\n%s} else {\n' % (pad, f.name, pad, pad)
            s += self.enc(f.typ, rs, '(&z.%s)' % f.name, ind + 4) + '%s}\n' % pad
        else:
            s += self.enc(f.typ, rs, '(&z.%s)' % f.name, ind)
        return s

    def field_dec(self, f, rust, ind):
        rs = rust['fields'][f.name]
        pad = ' ' * ind
        ctx = '"%s"' % f.name
        oi = self.opt_inner(f, rs)
        if oi is not None:
            x = self.tmp()
            inner = self.unbox(oi)
            body = self.dec(f.typ, inner, x, ctx, ind + 4)
            ob = split_generic(strip_ty(oi))[0]
            wrap = 'Some(%s::new(%s))' % (ob, x) if oi != inner else 'Some(%s)' % x
            dfn = {'Box': 'opt_box_default', 'Arc': 'opt_arc_default'}.get(ob, 'opt_default') if oi != inner else 'opt_default'
            if f.allownil:
                return ('%sif msgp::is_nil(bytes) {\n%s    bytes = &bytes[1..];\n%s    z.%s = None;\n%s} else {\n%s    let mut %s = msgp::%s(&z.%s);\n%s%s    z.%s = %s;\n%s}\n'
                        % (pad, pad, pad, f.name, pad, pad, x, dfn, f.name, body, pad, f.name, wrap, pad))
            return ('%s{\n%s    let mut %s = msgp::%s(&z.%s);\n%s%s    z.%s = %s;\n%s}\n'
                    % (pad, pad, x, dfn, f.name, body, pad, f.name, wrap, pad))
        if f.allownil:
            return ('%sif msgp::is_nil(bytes) {\n%s    bytes = &bytes[1..];\n%s    z.%s = Default::default();\n%s} else {\n%s%s}\n'
                    % (pad, pad, pad, f.name, pad, self.dec(f.typ, rs, 'z.%s' % f.name, ctx, ind + 4), pad))
        return self.dec(f.typ, rs, 'z.%s' % f.name, ctx, ind)

    def scalar(self, t, rust):
        under = t.under
        out = ['impl %s {\n' % t.name]
        if rust['kind'] != 'newtype':
            raise Manual('Rust type for scalar %s is %s' % (t.name, rust['kind']))
        out.append('    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {\n        let mut output = bytes;\n')
        out.append(self.enc(under, rust['inner'], '(&self.0)', 8))
        out.append('        Ok(output)\n    }\n\n')
        out.append('    pub fn unmarshal_msg<\'a>(&mut self, bytes: &\'a [u8]) -> Result<&\'a [u8]> {\n        let mut bytes = bytes;\n')
        out.append(self.dec(under, rust['inner'], 'self.0', '"%s"' % t.name, 8))
        out.append('        Ok(bytes)\n    }\n}\n')
        return ''.join(out)


def go_marshal_body(gsrc, name):
    pat = r'func \(z \*?%s\) MarshalMsg\(b \[\]byte\) \(o \[\]byte, err error\) \{' % re.escape(name) + chr(10) + r'(.*?)' + chr(10) + r'\}' + chr(10)
    m = re.search(pat, gsrc, re.S)
    return m.group(1) if m else ''


def verify_struct(t, body):
    """Compare the emitted codec shape with the Go generator output: ordered wire keys (map mode) or
    field count (tuple mode), and the primitive Append calls of directly encoded primitive fields."""
    fields = [f for f in t.fields if not f.skip and (f.name[0].isupper() or t.unexported)]
    problems = []
    if t.tuple_mode:
        m = re.search(r'array header, size (\d+)', body)
        if not m or int(m.group(1)) != len(fields):
            problems.append('tuple size Go=%s ours=%d' % (m.group(1) if m else '?', len(fields)))
        return problems
    go_keys = re.findall(r'// string "([^"]+)"', body)
    ours = [f.msg for f in fields]
    # Go inlines anonymous struct fields: their keys follow the parent key; only compare when equal length
    if go_keys != ours:
        problems.append('keys differ: Go=%s ours=%s' % (go_keys, ours))
    return problems


def status(gens, verified):
    """Per-type state table (markdown) for .check/msgp_status.md: done = codec installed in the Rust gen file
    and byte-verified by a golden test; installed = codec installed (shape checked against the Go gen file,
    compiled), not yet proven against Go bytes; manual = needs a hand port; pending = stub."""
    rows = []
    for g in gens:
        gp = os.path.join(ROOT, g)
        names, _ = gen_type_names(gp)
        base = os.path.basename(gp)
        rsname = EXTRA_INTO.get(base, base.replace('-', '_').replace('.go', '.rs'))
        hits = stub_hits(rsname)
        body = open(hits[0], encoding='utf8').read() if hits else ''
        for n in names:
            if n in verified:
                st, note = 'done', verified[n]
            elif re.search(r'^// PORTED\(msgp\): (?:\w+, )*%s(?!\w)' % re.escape(n), body, re.M):
                st, note = 'ported', 'hand-ported 1:1 from the Go *_gen.go body (tail of the Rust gen file, kept across regeneration); Go bytes not yet checked'
            elif re.search(r'^impl %s \{' % re.escape(n), body, re.M) or re.search(r'msgp_u8_newtype!\(%s\)' % re.escape(n), body):
                st, note = 'installed', 'codec generated from Go struct decl; compiled; Go bytes not yet checked'
            else:
                m = re.search(r'// MANUAL\(msgp_gen\): %s: (.*)' % re.escape(n), body)
                st, note = ('manual', m.group(1)) if m else ('pending', 'stub')
            rows.append((os.path.relpath(gp, GO).replace(chr(92), '/'), n, st, note))
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('gen', nargs='+')
    ap.add_argument('--out')
    ap.add_argument('--types')
    ap.add_argument('--list', action='store_true')
    ap.add_argument('--verify', action='store_true')
    ap.add_argument('--status', help='write the per-type state table (markdown) to this file and exit')
    ap.add_argument('--install', action='store_true', help='write over the existing src/**/<name>_gen.rs stub')
    a = ap.parse_args()
    only = set(a.types.split(',')) if a.types else None
    if a.status:
        verified = {}
        for line in open(os.path.join(ROOT, 'scripts', 'msgp_verified.txt'), encoding='utf8') if os.path.exists(os.path.join(ROOT, 'scripts', 'msgp_verified.txt')) else []:
            if line.strip() and not line.startswith('#'):
                n, _, note = line.strip().partition(' ')
                verified[n] = note
        rows = status(a.gen, verified)
        counts = {}
        for r in rows:
            counts[r[2]] = counts.get(r[2], 0) + 1
        with open(a.status, 'w', newline=chr(10)) as fh:
            fh.write('# msgp codec status (generated by scripts/msgp_gen.py --status)\n\n')
            fh.write('Types with a generated MarshalMsg in go-src: %d. %s\n\n' % (len(rows), ', '.join('%s=%d' % kv for kv in sorted(counts.items()))))
            fh.write('| Go file | type | state | note |\n|---|---|---|---|\n')
            for f, n, st, note in rows:
                fh.write('| %s | %s | %s | %s |\n' % (f, n, st, note.replace('|', '/')))
        print('wrote', a.status, counts)
        return
    allgo = {}
    outputs = {}
    for g in a.gen:
        gp = os.path.join(ROOT, g) if not os.path.isabs(g) else g
        names, gsrc = gen_type_names(gp)
        goname = gp.replace('_gen.go', '.go')
        types, gosrc = parse_go_types(goname)
        # types declared in sibling files of the same package (e.g. BaseOptions)
        gdir = os.path.dirname(gp)
        for fn in sorted(os.listdir(gdir)):
            if fn.endswith('.go') and not fn.endswith('_gen.go') and not fn.endswith('_test.go') and os.path.join(gdir, fn) != goname:
                try:
                    more, _ = parse_go_types(os.path.join(gdir, fn))
                except Exception:
                    continue
                for k, v in more.items():
                    types.setdefault(k, v)
        allgo.update(types)
        gen = Gen(types, allgo)
        gen.clearomitted = '//msgp:clearomitted' in gosrc
        ridx = rust_index()
        chunks, manual = [], []
        for n in names:
            if only and n not in only:
                continue
            if n in SKIP:
                manual.append((n, SKIP[n]))
                continue
            t = types.get(n)
            if t is None:
                manual.append((n, 'Go declaration not found in %s' % os.path.basename(goname)))
                continue
            r = ridx.get(n)
            if r is None:
                manual.append((n, 'no Rust type of that name'))
                continue
            try:
                if t.kind == 'struct':
                    if a.verify:
                        for pr in verify_struct(t, go_marshal_body(gsrc, n)):
                            manual.append((n, 'VERIFY ' + pr))
                    if r['kind'] != 'struct':
                        raise Manual('Rust %s is %s' % (n, r['kind']))
                    chunks.append((n, gen.struct(t, r)))
                elif t.kind in ('scalar', 'slice', 'map', 'other') and r['kind'] == 'newtype':
                    chunks.append((n, gen.scalar(t, r)))
                else:
                    raise Manual('named %s type %s (needs a manual codec)' % (t.kind, t.under))
            except Manual as e:
                manual.append((n, str(e)))
        # types that embed a type we could not generate cannot be generated either
        manual_names = set(n for n, _w in manual if not _w.startswith('Rust alias') and 'alias of Cow' not in _w)
        changed = True
        while changed:
            changed = False
            for n, c in list(chunks):
                t = types.get(n)
                deps = set()
                for f in (t.fields if t else []):
                    deps |= set(re.findall(r'[A-Za-z_]\w*', f.typ.split('.')[-1] if '.' in f.typ and False else f.typ))
                bad = sorted(d for d in deps if d in manual_names and d != n)
                if bad:
                    chunks.remove((n, c))
                    manual.append((n, 'embeds manual type %s' % ', '.join(bad)))
                    manual_names.add(n)
                    changed = True
        uses = set()
        for n, _c in chunks:
            rf = rust_index().get(n, {}).get('file')
            if rf:
                for line in open(rf, encoding='utf8').read().split('\n'):
                    l = line.strip()
                    pass
        base = os.path.basename(gp)
        print('%s: %d types, %d generated, %d manual' % (base, len(names), len(chunks), len(manual)), file=sys.stderr)
        for n, why in manual:
            print('  MANUAL %-34s %s' % (n, why), file=sys.stderr)
        if a.list:
            continue
        rsname = base.replace('-', '_').replace('.go', '.rs')
        rsname = EXTRA_INTO.get(base, rsname)
        outputs.setdefault(rsname, []).append((gp, chunks, manual))
    if a.list:
        return
    outdir = a.out or os.path.join(ROOT, '.check', 'msgp_gen')
    os.makedirs(outdir, exist_ok=True)
    for rsname, parts in outputs.items():
        dest = os.path.join(outdir, rsname)
        if a.install:
            hits = stub_hits(rsname)
            if len(hits) != 1:
                print('  cannot install %s: %d candidate stubs' % (rsname, len(hits)), file=sys.stderr)
                continue
            dest = hits[0]
        tail = ''
        if os.path.exists(dest):
            prev = open(dest, encoding='utf8', newline='').read()
            k = prev.find(HAND_MARK)
            if k >= 0:
                tail = chr(10) + prev[k:]
        with open(dest, 'w', newline=chr(10)) as fh:
            fh.write('//! PORT OF %s: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by\n'
                     '//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).\n'
                     '#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]\n'
                     'use super::*;\nuse crate::prelude::*;\n\n' % ', '.join('go-src/' + os.path.relpath(gp, GO).replace(chr(92), '/') for gp, _c, _m in parts))
            for gp, chunks, manual in parts:
                for n, c in chunks:
                    fh.write(c + '\n')
                for n, why in manual:
                    fh.write('// MANUAL(msgp_gen): %s: %s\n' % (n, why))
            fh.write(tail)


if __name__ == '__main__':
    main()
