#!/usr/bin/env python3
"""msgp_gen - emits the Rust MarshalMsg/UnmarshalMsg codecs of the types that travel as msgpack (xl.meta, storage and
peer REST, the grid, persisted metadata) from the checked-in model scripts/msgp_model.json.

The model says, per generated file (`*_gen.rs`), which types get a codec and for each field its wire key, source type, Rust
field, Rust type, and the `omitempty` / `allownil` tags; the semantics are those of the tinylib/msgp generator (map mode
and `msgp:tuple` array mode, signed versus unsigned integer markers, bin versus array of uint8, time ext 5, nil
handling of `allownil`). Everything a field needs on the wire is one expression built from the combinators of
`s3lite-msgp` (`codec_helpers.rs`), so every emitted function stays inside the rulebook limits (at most 30 lines,
complexity 10, nesting 4, 5 arguments) and uses full-word names; no lint is silenced in the output.

USAGE (from the repository root; Python 3.9, standard library only)
    python scripts/msgp_gen.py --check          regenerate in memory, exit 1 when any `*_gen.rs` differs (CI, scripts/tests)
    python scripts/msgp_gen.py --write          rewrite the generated files
    python scripts/msgp_gen.py --extract SOURCES rebuild scripts/msgp_model.json from a checkout of the reference sources
                                                 (not part of the repository) and the Rust types of the tree
    python scripts/msgp_gen.py --status OUT.md  per type state table (generated / hand written / verified)

A generated file is: header, the generated codecs, then (optionally) the line `// ===== HAND-PORTED` and everything
after it, which is written by hand (codecs the model cannot express) and survives regeneration untouched.
"""
import argparse
import difflib
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MODEL = os.path.join(ROOT, 'scripts', 'msgp_model.json')
VERIFIED = os.path.join(ROOT, 'scripts', 'msgp_verified.txt')
HAND_MARK = '// ===== HAND-PORTED'
TEST_MODULE = '#[cfg(test)]\nmod tests;\n'
HAND_MARK_TEXT = HAND_MARK + ' (kept by scripts/msgp_gen.py when it regenerates this file) ====='

# limits of the rulebook (clippy.toml) the emitted functions stay below
CHUNK_LINES = 22        # statements per emitted function (the function adds its signature, header and result)
CHUNK_BRANCHES = 8      # `if` branches per emitted function


class Manual(Exception):
    """The model cannot express a type: it stays hand written."""


# --------------------------------------------------------------------------- vocabulary

INT_BITS = {'int': 'i64', 'int8': 'i8', 'int16': 'i16', 'int32': 'i32', 'int64': 'i64',
            'uint': 'u64', 'uint8': 'u8', 'uint16': 'u16', 'uint32': 'u32', 'uint64': 'u64', 'byte': 'u8'}
# the primitives s3lite-msgp has; anything else is reported as manual until the primitive exists
READ_FN = {'int': 'read_int_bytes', 'int8': 'read_int8_bytes', 'int32': 'read_int32_bytes', 'int64': 'read_int64_bytes',
           'uint': 'read_uint_bytes', 'uint8': 'read_uint8_bytes', 'uint32': 'read_uint32_bytes', 'uint64': 'read_uint64_bytes'}
APP_FN = {'int': 'append_int', 'int32': 'append_int32', 'int64': 'append_int64',
          'uint': 'append_uint', 'uint8': 'append_uint8', 'uint32': 'append_uint32', 'uint64': 'append_uint64'}
NUMERIC = {'i8', 'i16', 'i32', 'i64', 'isize', 'u8', 'u16', 'u32', 'u64', 'usize', 'f32', 'f64'}
PRIM_RS = NUMERIC | {'String', 'str', 'bool'}
SETS = ('HashSet', 'BTreeSet')
MAPS = ('HashMap', 'BTreeMap', 'IndexMap')

# Newtypes of internal/bucket/replication (not nameable from cmd without a new module edge): fields of these types
# are encoded inline through the public tuple field, so they need no inherent codec of their own.
FOREIGN_NEWTYPE = {
    'replication.StatusType': ('string', 'String'),
    'replication.VersionPurgeStatusType': ('string', 'String'),
    'replication.Type': ('int32', 'i32'),
    'VersionPurgeStatusType': ('string', 'String'),
    'BitrotAlgorithm': ('uint', 'u32'),
}

# Types whose `marshal_msg` cannot fail (it returns the bytes, not a Result): the hand written usage cache codecs
# The types of the files below this path encode without any error path: `encode_msg` returns the bytes and `marshal_msg`
# is the `Result` wrapper the callers use (see load_model); the encoders of other crates call `encode_msg` for them.
CANNOT_FAIL_FILES = 'crates/s3lite-types/'
# Model flags: a struct of the set has the `marshal_msg` wrapper unless `no_marshal_msg` (nothing calls it); a scalar has it
# only with `marshal_msg` (the callers use `encode_msg`).
# the site replication statistics of s3lite-admin-types encode the same way (their `encode_msg` is hand written)
CANNOT_FAIL_ENCODERS = {'madmin.RStat', 'madmin.TimedErrStats', 'madmin.LatencyStat', 'ProxyMetric', 'BucketMetadata', 'metacache', 'listPathOptions', 'healingTracker', 'MetricDescription', 'MetricV2', 'MetricsGroupOpts', 'MetricsGroupV2',
                       # the pool decommission and rebalance records of s3lite-pools (and the hand written PoolStatus / RebalStatus they hold)
                       'PoolStatus', 'poolMeta', 'poolSpaceInfo', 'rebalStatus', 'rebalanceInfo', 'rebalanceMeta', 'rebalanceMetrics', 'rebalanceStats', 'rstats',
                       # the batch job definitions and records of s3lite-batch
                       'batchJobSubmitter', 'batchJobInfo', 'BatchJobPrefix', 'BatchJobRequest', 'BatchJobExpire', 'BatchJobExpireFilter', 'BatchJobExpirePurge',
                       'BatchJobKeyRotateEncryption', 'BatchJobKeyRotateFlags', 'BatchJobKeyRotateV1', 'BatchKeyRotateFilter', 'BatchKeyRotateNotification', 'BatchKeyRotationType',
                       'BatchJobReplicateCredentials', 'BatchJobReplicateFlags', 'BatchJobReplicateResourceType', 'BatchJobReplicateSource', 'BatchJobReplicateTarget',
                       'BatchJobReplicateV1', 'BatchReplicateFilter',
                       # the resync and site replication statistics values of s3lite-service-core
                       'ResyncStatusType', 'TargetReplicationResyncStatus', 'ResyncTarget', 'MRFReplicateEntry', 'SiteResyncStatus', 'SRMetric'}
INFALLIBLE_ENCODERS = {'allTierStats', 'currentScannerCycle', 'dataUsageCache', 'dataUsageCacheInfo', 'dataUsageEntry',
                       'dataUsageHash', 'sizeHistogram', 'tierStats', 'versionsHistogram'}

SKIP = {
    'decomError': 'no codec in use in the port (an error value held in memory)',
    'rebalanceMetric': 'no codec in use in the port (a metric tag that is never sent)',
    'InQueueStats': 'no codec in use in the port (the statistics are only held in memory)',
    'checksumInfoJSON': 'JSON form of the checksum info: never written as msgp in the port',
    'xlMetaDataDirDecoder': 'decode-only helper that reads just the data dir of a version (hand written reader)',
}


def norm(name):
    return re.sub(r'[^a-z0-9]', '', name.lower())


def snake(name):
    """CamelCase -> snake_case for the names of the free functions of alias types."""
    name = re.sub(r'(.)([A-Z][a-z]+)', r'\1_\2', name)
    return re.sub(r'([a-z0-9])([A-Z])', r'\1_\2', name).lower()


def split_generic(type_text):
    """'HashMap<String, Vec<u8>>' -> ('HashMap', ['String', 'Vec<u8>'])"""
    match = re.match(r'^([\w:]+)<(.*)>$', type_text)
    if not match:
        return type_text, []
    args, depth, current = [], 0, ''
    for char in match.group(2):
        if char == '<':
            depth += 1
        elif char == '>':
            depth -= 1
        if char == ',' and depth == 0:
            args.append(current.strip())
            current = ''
        else:
            current += char
    args.append(current.strip())
    return match.group(1), args


class Val:
    """A value the encoder reads: `recv` is usable as a method receiver, `ref` as a reference, `val` as a copy."""

    def __init__(self, recv, ref, val):
        self.recv, self.ref, self.val = recv, ref, val

    @staticmethod
    def place(path):
        return Val(path, '&' + path, path)

    @staticmethod
    def reference(name):
        return Val(name, name, '*' + name)

    def dot(self, member):
        return Val(self.recv + '.' + member, '&' + self.recv + '.' + member, self.recv + '.' + member)


class Slot:
    """A place the decoder fills: `place` is usable for fields, indexing and method calls, `mutref` as `&mut T`."""

    def __init__(self, place, mutref):
        self.place, self.mutref = place, mutref

    @staticmethod
    def of(path):
        return Slot(path, '&mut ' + path)

    @staticmethod
    def reference(name):
        return Slot(name, name)

    def dot(self, member):
        return Slot.of(self.place + '.' + member)


# --------------------------------------------------------------------------- code generation

class Gen:
    """Expressions for one file of the model (`go_types`: named non-struct source types, `rust_types`: kinds of Rust types)."""

    def __init__(self, spec):
        self.go_types = spec.get('go_types', {})
        self.rust_types = spec.get('rust_types', {})

    # ---- types
    def strip_ty(self, type_text, depth=0):
        text = type_text.strip()
        text = re.sub(r'\bchrono::', '', text)
        text = re.sub(r'\bstd::collections::', '', text)
        if depth < 4 and re.match(r'^\w+$', text):
            known = self.rust_types.get(text)
            if known is not None and known['kind'] == 'alias' and text not in PRIM_RS:
                return self.strip_ty(known['inner'], depth + 1)
        return text

    def rust_kind(self, go):
        """The Rust type of a source type name (the Rust name is a respelling of the source one) or None."""
        key = norm(go.split('.')[-1])
        return next((info for name, info in sorted(self.rust_types.items()) if norm(name) == key), None)

    def underlying(self, go, rs):
        """Named source scalar whose Rust side is a plain alias: codec by the underlying primitive."""
        named = self.go_types.get(go.split('.')[-1])
        if named is None or named['kind'] not in ('scalar', 'slice', 'map', 'other'):
            return None
        stripped = self.strip_ty(rs)
        short = stripped.split('::')[-1]
        plain = short in PRIM_RS or stripped.startswith(('Cow', 'Vec<', 'HashMap<', 'HashSet<', '['))
        if norm(short) != norm(go) and plain:
            return named['under']
        known = self.rust_kind(go)
        if known is not None and known['kind'] == 'newtype':
            return None
        if known is not None and known['kind'] == 'enum':
            raise Manual('Rust enum for scalar %s' % go)
        return named['under']

    @staticmethod
    def unbox(type_text):
        base, args = split_generic(type_text)
        return args[0] if base in ('Box', 'Arc') else type_text

    # ---- closures
    def enc_closure(self, go, rs, name='item'):
        """(parameters, expression, whether the expression is a Result) of an item encoder."""
        expr, fallible = self.enc(go, rs, Val.reference(name))
        return '|output, %s|' % name, expr, fallible

    def container(self, name, source, *closures):
        """(expression, whether it is a Result) of a container combinator over `source` with the item encoders `closures`."""
        call, texts, fallible = self.combinator(name, *closures)
        return '%s(output, %s, %s)' % (call, source, ', '.join(texts)), fallible

    @staticmethod
    def combinator(name, *closures):
        """(call of the combinator, closure texts, whether the call is a Result): the `*_of` combinator when some closure
        returns a Result (the others are wrapped in `Ok`), the `*_with` one, which cannot fail, when none does."""
        fallible = any(flag for _, _, flag in closures)
        texts = ['%s %s' % (params, ('Ok(%s)' % expr) if fallible and not flag else expr) for params, expr, flag in closures]
        return 'msgp::append_%s_%s' % (name, 'of' if fallible else 'with'), texts, fallible

    def dec_closure(self, go, rs):
        return '|bytes, slot| %s' % self.dec(go, rs, Slot.reference('slot'))

    # ---- encode: returns (expression of the new output buffer, whether the expression is a Result)
    def enc(self, go, rs, val):
        go, rs = go.strip(), self.strip_ty(rs)
        if go in INT_BITS:
            if go not in APP_FN or rs not in NUMERIC:
                raise Manual('integer %s with Rust type %s' % (go, rs))
            return 'msgp::%s(output, %s as %s)' % (APP_FN[go], val.val, INT_BITS[go]), False
        if go == 'string':
            self.require_text(rs)
            return 'msgp::append_string(output, %s)' % val.ref, False
        if go == 'bool':
            if rs != 'bool':
                raise Manual('bool with Rust type %s' % rs)
            return 'msgp::append_bool(output, %s)' % val.val, False
        if go in ('float64', 'float32'):
            if rs not in NUMERIC:
                raise Manual('float with Rust type %s' % rs)
            return 'msgp::append_%s(output, %s as %s)' % (go, val.val, 'f64' if go == 'float64' else 'f32'), False
        if go == 'time.Time':
            if rs != 'Timestamp':
                raise Manual('time with Rust type %s' % rs)
            return 'msgp::append_wire_time(output, %s.clone())' % val.recv, False
        if go in ('time.Duration', 'xtime.Duration'):
            return self.enc_duration(rs, val), False
        if go == '[]byte' or re.match(r'^\[[\w.]+\]byte$', go):
            return 'msgp::append_bytes(output, &%s[..])' % val.recv, False
        if go.startswith('*'):
            return self.enc_pointer(go, rs, val)
        if go.startswith('[]'):
            return self.enc_slice(go, rs, val)
        match = re.match(r'^\[([\w.]+)\](.+)$', go)
        if match:
            if not rs.startswith('['):
                raise Manual('array with Rust type %s' % rs)
            inner = rs[1:rs.rindex(';')].strip()
            return self.container('array', '%s.iter()' % val.recv, self.enc_closure(match.group(2), inner))
        match = re.match(r'^map\[(.+?)\]struct\{\}$', go)
        if match:
            base, args = split_generic(rs)
            if base not in SETS or len(args) != 1:
                raise Manual('set with Rust type %s' % rs)
            return self.container('set', '%s.iter()' % val.recv, self.enc_closure(match.group(1), args[0], 'key'))
        match = re.match(r'^map\[(.+?)\](.+)$', go)
        if match:
            return self.enc_map(match, rs, val)
        if go in FOREIGN_NEWTYPE:
            inner_go, inner_rs = FOREIGN_NEWTYPE[go]
            return self.enc(inner_go, inner_rs, val.dot('0'))
        return self.enc_named(go, rs, val)

    @staticmethod
    def require_text(rs):
        if rs not in ('String', 'str') and not rs.startswith(('Cow<', 'Arc<str', 'Box<str')):
            raise Manual('string with Rust type %s' % rs)

    @staticmethod
    def enc_duration(rs, val):
        if rs.endswith('xtime::Duration'):
            return 'msgp::append_duration(output, %s.0.as_nanos() as i64)' % val.recv
        if rs in ('Duration', 'std::time::Duration'):
            return 'msgp::append_duration(output, %s.as_nanos() as i64)' % val.recv
        if rs not in NUMERIC:
            raise Manual('duration with Rust type %s' % rs)
        return 'msgp::append_duration(output, %s as i64)' % val.val

    def enc_pointer(self, go, rs, val):
        base, args = split_generic(rs)
        if base == 'Box':
            return self.enc(go[1:], args[0], val)
        if base != 'Option':
            return self.enc(go[1:], rs, val)    # the Rust side holds the value itself: it is never nil
        inner = self.unbox(args[0])
        option = val.recv + (('.as_deref()') if inner != args[0] else '.as_ref()')
        return self.container('option', option, self.enc_closure(go[1:], inner, 'value'))

    def enc_slice(self, go, rs, val):
        base, args = split_generic(rs)
        if base not in ('Vec', 'Nilable', 'msgp::Nilable'):
            raise Manual('slice with Rust type %s' % rs)
        inner = args[0]
        if base.endswith('Nilable'):
            inner = split_generic(self.strip_ty(inner))[1][0]
        return self.container('array', '%s.iter()' % val.recv, self.enc_closure(go[2:], inner))

    def enc_map(self, match, rs, val):
        base, args = split_generic(rs)
        if base.endswith('Nilable'):
            base, args = split_generic(self.strip_ty(args[0]))
        if base not in MAPS or len(args) != 2:
            raise Manual('map with Rust type %s' % rs)
        return self.container('map', '%s.iter()' % val.recv, self.enc_closure(match.group(1), args[0], 'key'), self.enc_closure(match.group(2), args[1], 'value'))

    def enc_named(self, go, rs, val):
        if not re.match(r'^[\w.]+$', go):
            raise Manual('cannot encode Go type %s' % go)
        under = self.underlying(go, rs)
        if under:
            return self.enc(under, rs, val)
        if go.startswith(('admin_types.', 'xtime.')):
            raise Manual('external type %s (codec lives in a library)' % go)
        if go in CANNOT_FAIL_ENCODERS:
            return '%s.encode_msg(output)' % val.recv, False
        return '%s.marshal_msg(output)' % val.recv, go not in INFALLIBLE_ENCODERS

    # ---- decode: returns an expression of type Result<&[u8]> that reads from `bytes` into the slot
    def dec(self, go, rs, slot):
        go, rs = go.strip(), self.strip_ty(rs)
        if go in INT_BITS:
            if go not in READ_FN or rs not in NUMERIC:
                raise Manual('integer %s with Rust type %s' % (go, rs))
            return 'msgp::read_value_into(bytes, %s, msgp::%s)' % (slot.mutref, READ_FN[go])
        if go == 'string':
            self.require_text(rs)
            return 'msgp::read_value_into(bytes, %s, msgp::read_string_bytes)' % slot.mutref
        if go == 'bool':
            return 'msgp::read_value_into(bytes, %s, msgp::read_bool_bytes)' % slot.mutref
        if go in ('float64', 'float32'):
            if rs not in NUMERIC:
                raise Manual('float with Rust type %s' % rs)
            return 'msgp::read_value_into(bytes, %s, msgp::read_%s_bytes)' % (slot.mutref, go)
        if go == 'time.Time':
            return 'msgp::read_value_into(bytes, %s, msgp::read_wire_time_bytes)' % slot.mutref
        if go in ('time.Duration', 'xtime.Duration'):
            return self.dec_duration(rs, slot)
        if go == '[]byte':
            return 'msgp::read_value_into(bytes, %s, msgp::read_bytes_bytes)' % slot.mutref
        if re.match(r'^\[[\w.]+\]byte$', go):
            return 'msgp::read_exact_bytes(bytes, &mut %s[..])' % slot.place
        if go.startswith('*'):
            return self.dec_pointer(go, rs, slot)
        if go.startswith('[]'):
            return self.dec_slice(go, rs, slot)
        match = re.match(r'^\[([\w.]+)\](.+)$', go)
        if match:
            if not rs.startswith('['):
                raise Manual('array with Rust type %s' % rs)
            inner = rs[1:rs.rindex(';')].strip()
            return 'msgp::read_fixed_array_into(bytes, &mut %s[..], %s)' % (slot.place, self.dec_closure(match.group(2), inner))
        match = re.match(r'^map\[(.+?)\]struct\{\}$', go)
        if match:
            base, args = split_generic(rs)
            if base not in SETS or len(args) != 1:
                raise Manual('set with Rust type %s' % rs)
            return 'msgp::read_set_into(bytes, %s, %s)' % (slot.mutref, self.dec_closure(match.group(1), args[0]))
        match = re.match(r'^map\[(.+?)\](.+)$', go)
        if match:
            return self.dec_map(match, rs, slot)
        if go in FOREIGN_NEWTYPE:
            inner_go, inner_rs = FOREIGN_NEWTYPE[go]
            return self.dec(inner_go, inner_rs, slot.dot('0'))
        return self.dec_named(go, rs, slot)

    @staticmethod
    def dec_duration(rs, slot):
        if rs.endswith('xtime::Duration'):
            return ('msgp::read_mapped_into(bytes, %s, msgp::read_duration_bytes, '
                    '|target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64))' % slot.mutref)
        if rs not in NUMERIC and rs not in ('Duration', 'std::time::Duration'):
            raise Manual('duration with Rust type %s' % rs)
        return 'msgp::read_value_into(bytes, %s, msgp::read_duration_bytes)' % slot.mutref

    def dec_pointer(self, go, rs, slot):
        base, args = split_generic(rs)
        if base == 'Box':
            return 'msgp::read_box_into(bytes, %s, %s)' % (slot.mutref, self.dec_closure(go[1:], args[0]))
        if base != 'Option':
            raise Manual('pointer field with non-Option Rust type %s' % rs)
        inner_base, inner_args = split_generic(args[0])
        reader = {'Box': 'read_boxed_option_into', 'Arc': 'read_shared_option_into'}.get(inner_base, 'read_option_into')
        inner = inner_args[0] if inner_base in ('Box', 'Arc') else args[0]
        return 'msgp::%s(bytes, %s, %s)' % (reader, slot.mutref, self.dec_closure(go[1:], inner))

    def dec_slice(self, go, rs, slot):
        base, args = split_generic(rs)
        if base == 'Vec':
            return 'msgp::read_array_into(bytes, %s, %s)' % (slot.mutref, self.dec_closure(go[2:], args[0]))
        if base.endswith('Nilable'):
            inner_base, inner_args = split_generic(self.strip_ty(args[0]))
            if inner_base == 'Vec':
                return 'msgp::read_array_into(bytes, &mut *%s, %s)' % (slot.place, self.dec_closure(go[2:], inner_args[0]))
        raise Manual('slice with Rust type %s' % rs)

    def dec_map(self, match, rs, slot):
        base, args = split_generic(rs)
        target = slot.mutref
        if base.endswith('Nilable'):
            base, args = split_generic(self.strip_ty(args[0]))
            target = '&mut *%s' % slot.place
        if base not in MAPS or len(args) != 2:
            raise Manual('map with Rust type %s' % rs)
        reader = 'read_map_into'
        value_go = match.group(2).strip()
        if value_go.startswith('*') and split_generic(self.strip_ty(args[1]))[0] not in ('Option', 'Box', 'Arc'):
            reader, value_go = 'read_present_map_into', value_go[1:]    # the Rust map holds values: a nil entry is dropped
        return 'msgp::%s(bytes, %s, %s, %s)' % (reader, target, self.dec_closure(match.group(1), args[0]), self.dec_closure(value_go, args[1]))

    def dec_named(self, go, rs, slot):
        if not re.match(r'^[\w.]+$', go):
            raise Manual('cannot decode Go type %s' % go)
        under = self.underlying(go, rs)
        if under:
            return self.dec(under, rs, slot)
        if go.startswith(('admin_types.', 'xtime.')):
            raise Manual('external type %s (codec lives in a library)' % go)
        return '%s.unmarshal_msg(bytes)' % slot.place

    # ---- fields
    def omit_condition(self, field):
        """(expression that is true when the field is omitted, expression that is true when it is written)."""
        rs = self.strip_ty(field['rust_type'])
        base, _ = split_generic(rs)
        path = 'self.' + field['rust']
        if base.endswith('Nilable'):
            return '%s.is_nil()' % path, '!%s.is_nil()' % path
        if field['go_type'].strip() == 'string':
            return '%s.is_empty()' % path, '!%s.is_empty()' % path
        if base == 'Option':
            return '%s.is_none()' % path, '%s.is_some()' % path
        if base in ('Vec',) + MAPS or field['go_type'].startswith(('[]', 'map[')):
            return '%s.is_empty()' % path, '!%s.is_empty()' % path
        raise Manual('omitempty on %s' % field['go_type'])

    def opt_inner(self, field):
        """Inner type when the Rust field is an Option although the source field is not a pointer."""
        base, args = split_generic(self.strip_ty(field['rust_type']))
        if base == 'Option' and not field['go_type'].strip().startswith('*'):
            return args[0]
        return None

    @staticmethod
    def empty_encoder(go):
        go = go.strip()
        if go == '[]byte':
            return '|output| msgp::append_bytes(output, &[])'
        if go.startswith('[]'):
            return '|output| msgp::append_array_header(output, 0)'
        if go.startswith('map['):
            return '|output| msgp::append_map_header(output, 0)'
        raise Manual('Option<..> Rust field for Go type %s' % go)

    def present_value_encode(self, field):
        """Statement lines that append the value `value` of an omitempty Option field that is present (None is omitted, so
        there is no encoder for it)."""
        inner = self.unbox(self.opt_inner(field))
        _, expr, fallible = self.enc_closure(field['go_type'], inner, 'value')
        return ['output = %s%s;' % (expr, '?' if fallible else '')]

    def field_value_encode(self, field):
        """Statement lines that append the value of a field to `output`."""
        go, rs = field['go_type'], self.strip_ty(field['rust_type'])
        val = Val.place('self.' + field['rust'])
        inner = self.opt_inner(field)
        if inner is not None:
            inner = self.unbox(inner)
            params, expr, fallible = self.enc_closure(go, inner, 'value')
            absent = '|output| msgp::append_nil(output)' if field['allownil'] else self.empty_encoder(go)
            encode = '%s %s' % (params, expr)
            return ['output = msgp::append_option_or%s(output, self.%s.as_ref(), %s, %s)%s;' % ('' if fallible else '_with', field['rust'], absent, encode, '?' if fallible else '')]
        if field['allownil']:
            empty = self.omit_condition(field)[0]
            expr, fallible = self.enc(go, rs, val)
            return ['output = msgp::append_nil_when%s(output, %s, |output| %s)%s;' % ('' if fallible else '_with', empty, expr, '?' if fallible else '')]
        expr, fallible = self.enc(go, rs, val)
        return ['output = %s%s;' % (expr, '?' if fallible else '')]

    def field_value_decode(self, field):
        """Expression of type Result<&[u8]> reading a field value."""
        go, rs = field['go_type'], self.strip_ty(field['rust_type'])
        slot = Slot.of('self.' + field['rust'])
        inner = self.opt_inner(field)
        if inner is not None:
            base, args = split_generic(self.strip_ty(inner))
            if base in ('Box', 'Arc'):
                raise Manual('Option<%s<..>> for the non pointer Go field %s' % (base, field['go_name']))
            reader = 'read_option_into' if field['allownil'] else 'read_some_into'
            return 'msgp::%s(bytes, %s, %s)' % (reader, slot.mutref, self.dec_closure(go, inner))
        if field['allownil'] and not split_generic(rs)[0].endswith('Nilable'):
            return 'msgp::read_default_on_nil_into(bytes, %s, %s)' % (slot.mutref, self.dec_closure(go, rs))
        if field['allownil']:
            inner_rs = split_generic(rs)[1][0]
            reader_closure = self.dec_closure(go, inner_rs)
            return 'msgp::read_nilable_into(bytes, %s, %s)' % (slot.mutref, reader_closure)
        return self.dec(go, rs, slot)


# --------------------------------------------------------------------------- struct, scalar, alias emitters

def fn_text(signature, body, indent=4, doc=None):
    """A function: optional doc line, signature (ends with `{`), body lines (already relative), closing brace."""
    pad = ' ' * indent
    lines = []
    if doc:
        lines.append('%s/// %s' % (pad, doc))
    lines.append('%s%s {' % (pad, signature))
    lines.extend(('%s    %s' % (pad, line)) if line else '' for line in body)
    lines.append('%s}' % pad)
    return '\n'.join(lines) + '\n'


def chunk_statements(items, max_lines=CHUNK_LINES, max_branches=CHUNK_BRANCHES):
    """Split [(lines, branches)] into groups that stay inside the line and branch budget of one function."""
    groups, current, used_lines, used_branches = [], [], 0, 0
    for lines, branches in items:
        if current and (used_lines + len(lines) > max_lines or used_branches + branches > max_branches):
            groups.append(current)
            current, used_lines, used_branches = [], 0, 0
        current.append(lines)
        used_lines += len(lines)
        used_branches += branches
    if current:
        groups.append(current)
    return groups


def wire_key(field):
    """The expression of a field's wire key: the literal of the model, or `wire_ident`, a static ident of the Rust code."""
    return '%s.get()' % field['wire_ident'] if 'wire_ident' in field else '"%s"' % field['wire']


def const_name(rust):
    return snake(rust.split('::')[-1]).upper() + '_FIELDS'


def table_ref(rust, fields):
    return ('&%s' if any('wire_ident' in field for field in fields) else '%s') % const_name(rust)


class StructEmitter:
    def __init__(self, gen, spec):
        self.gen, self.spec = gen, spec
        self.rust = spec.get('rust_path', spec['rust'])
        self.fields = spec['fields']
        self.tuple_mode = spec.get('tuple', False)
        self.omitted = [field for field in self.fields if field['omitempty']]
        self.cannot_fail = spec['go'] in CANNOT_FAIL_ENCODERS

    # ---- marshal
    def encode_items(self):
        items = []
        for field in self.fields:
            key_line = [] if self.tuple_mode else ['output = msgp::append_string(output, %s);' % wire_key(field)]
            if field['omitempty'] and not self.tuple_mode and self.gen.opt_inner(field) is not None:
                lines = key_line + self.gen.present_value_encode(field)
                items.append((['if let Some(value) = self.%s.as_ref() {' % field['rust']] + ['    ' + line for line in lines] + ['}'], 1))
                continue
            lines = key_line + self.gen.field_value_encode(field)
            if field['omitempty'] and not self.tuple_mode:
                _, present = self.gen.omit_condition(field)
                items.append((['if %s {' % present] + ['    ' + line for line in lines] + ['}'], 1))
            else:
                items.append((lines, 0))
        return items

    def marshal(self):
        count = len(self.fields)
        header = ('msgp::append_array_header(bytes, %d)' % count) if self.tuple_mode else None
        if not self.tuple_mode:
            header = 'msgp::append_map_header(bytes, %s)' % ('self.wire_field_count()' if self.omitted else str(count))
        result = 'Vec<u8>' if self.cannot_fail else 'Result<Vec<u8>>'
        succeed, try_ = ('%s', '') if self.cannot_fail else ('Ok(%s)', '?')
        name = 'encode_msg' if self.cannot_fail else 'marshal_msg'
        signature = 'pub fn %s(&self, bytes: Vec<u8>) -> %s' % (name, result)
        doc = 'EncodeMsg appends the encoding (it cannot fail)' if self.cannot_fail else 'MarshalMsg implements msgp.Marshaler'
        if not self.fields:
            return self.with_marshal_wrapper(fn_text(signature, [succeed % header], doc=doc))
        groups = chunk_statements(self.encode_items())
        out = []
        body = ['let mut output = %s;' % header]
        if len(groups) <= 1:
            body += [line for group in groups for lines in group for line in lines]
        else:
            for index in range(len(groups)):
                body.append('output = self.encode_fields_%d(output)%s;' % (index + 1, try_))
                out.append(fn_text('fn encode_fields_%d(&self, mut output: Vec<u8>) -> %s' % (index + 1, result),
                                   [line for lines in groups[index] for line in lines] + [succeed % 'output']))
        body.append(succeed % 'output')
        if self.cannot_fail and any('?;' in line for line in body + [line for helper in out for line in helper.splitlines()]):
            raise AssertionError('%s is listed as an encoder that cannot fail but a field of it can fail: %s' % (self.spec['go'], [line for line in body + [l for h in out for l in h.splitlines()] if '?;' in line]))
        text = self.with_marshal_wrapper(fn_text(signature, body, doc=doc))
        return text + ''.join('\n' + helper for helper in out) + self.wire_field_count()

    def with_marshal_wrapper(self, text):
        """`marshal_msg` of an encoder that cannot fail: the `Result` the callers and the golden tests expect."""
        if not self.cannot_fail or self.spec.get('no_marshal_msg'):
            return text
        return text +'\n' + fn_text('pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>', ['Ok(self.encode_msg(bytes))'], doc='MarshalMsg implements msgp.Marshaler')

    def wire_field_count(self):
        """The map size on the wire: all fields minus the omitted `omitempty` ones."""
        if not self.omitted or self.tuple_mode:
            return ''
        conditions = [self.gen.omit_condition(field)[0] for field in self.omitted]
        groups = [conditions[start:start + 20] for start in range(0, len(conditions), 20)]
        count = 'omitted.iter().filter(|flag| **flag).count() as u32'
        if len(groups) == 1:
            return '\n' + fn_text('fn wire_field_count(&self) -> u32', ['let omitted = [%s];' % ', '.join(groups[0]), '%d - %s' % (len(self.fields), count)])
        text, names = '', []
        for index, group in enumerate(groups):
            names.append('omitted_field_count_%d' % (index + 1))
            text += '\n' + fn_text('fn %s(&self) -> u32' % names[-1], ['let omitted = [%s];' % ', '.join(group), count])
        total = ' + '.join('self.%s()' % name for name in names)
        return text + '\n' + fn_text('fn wire_field_count(&self) -> u32', ['%d - (%s)' % (len(self.fields), total)])

    # ---- unmarshal
    def decode_field_name(self, field):
        return 'decode_field_' + field['rust'].lstrip('_')

    def field_decoders(self):
        out = []
        for field in self.fields:
            expr = self.gen.field_value_decode(field)
            path = wire_key(field) if 'wire_ident' in field else '"%s"' % field['go_name']
            body = ['msgp::wrap(%s, &[%s])' % (expr, path)]
            out.append(fn_text("fn %s<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>" % self.decode_field_name(field), body))
        return out

    def unmarshal(self):
        count = len(self.fields)
        if self.tuple_mode:
            return self.unmarshal_tuple(count)
        if self.spec.get('clearomitted') and self.omitted:
            body = ['let (rest, seen) = msgp::read_map_fields_masked(self, bytes, %s)?;' % table_ref(self.rust, self.fields)]
            groups = chunk_statements([(['msgp::clear_unless_seen(seen, 0x%x, &mut self.%s);' % (1 << index, field['rust'])], 0)
                                       for index, field in enumerate(self.omitted)], max_lines=20)
            helpers = ''
            for index, group in enumerate(groups):
                name = 'clear_omitted_fields_%d' % (index + 1)
                body.append('self.%s(seen);' % name)
                helpers += '\n' + fn_text('fn %s(&mut self, seen: u32)' % name, [line for lines in group for line in lines])
            body.append('Ok(rest)')
        else:
            body, helpers = ['msgp::read_map_fields(self, bytes, %s)' % table_ref(self.rust, self.fields)], ''
        text = fn_text("pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>", body, doc='UnmarshalMsg implements msgp.Unmarshaler')
        return text + helpers + ''.join('\n' + item for item in self.field_decoders())

    def unmarshal_tuple(self, count):
        groups = chunk_statements([(['bytes = self.%s(bytes)?;' % self.decode_field_name(field)], 0) for field in self.fields], max_lines=20)
        body = ['let mut bytes = msgp::read_tuple_header(bytes, %d)?;' % count]
        helpers = ''
        if len(groups) <= 1:
            body += [line for group in groups for lines in group for line in lines]
        else:
            for index, group in enumerate(groups):
                name = 'decode_fields_%d' % (index + 1)
                body.append('bytes = self.%s(bytes)?;' % name)
                helpers += '\n' + fn_text("fn %s<'a>(&mut self, mut bytes: &'a [u8]) -> Result<&'a [u8]>" % name,
                                          [line for lines in group for line in lines] + ['Ok(bytes)'])
        body.append('Ok(bytes)')
        text = fn_text("pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>", body, doc='UnmarshalMsg implements msgp.Unmarshaler')
        return text + helpers + ''.join('\n' + item for item in self.field_decoders())

    def table(self):
        if self.tuple_mode:
            return ''
        # A wire name that follows the vendor name is known at run time only: such a table is built on first use.
        lazy = any('wire_ident' in field for field in self.fields)
        if lazy:
            lines = ['static %s: std::sync::LazyLock<Vec<msgp::FieldDecoder<%s>>> = std::sync::LazyLock::new(|| vec![' % (const_name(self.rust), self.rust)]
        else:
            lines = ['const %s: &[msgp::FieldDecoder<%s>] = &[' % (const_name(self.rust), self.rust)]
        if not self.fields:
            return lines[0] + '];\n'
        bit = 0
        for field in self.fields:
            method = '%s::%s' % (self.rust, self.decode_field_name(field))
            if field['omitempty'] and self.spec.get('clearomitted'):
                lines.append('    msgp::FieldDecoder { name: %s, bit: 0x%x, decode: %s },' % (wire_key(field), 1 << bit, method))
                bit += 1
            else:
                lines.append('    msgp::FieldDecoder { name: %s, bit: 0, decode: %s },' % (wire_key(field), method))
        lines.append(']);' if lazy else '];')
        return '\n'.join(lines) + '\n'

    def emit(self):
        if len(self.omitted) > 32:
            raise Manual('more than 32 omitempty fields')
        return 'impl %s {\n%s\n%s}\n\n%s' % (self.rust, self.marshal(), self.unmarshal(), self.table())


def emit_scalar(gen, spec):
    """impl block of a Rust newtype of a source scalar (or slice / map / array) type: the value is the field `.0`."""
    rust, under = spec['rust'], spec['under']
    expr, fallible = gen.enc(under, spec['rust_inner'], Val.place('self.0'))
    cannot_fail = spec['go'] in CANNOT_FAIL_ENCODERS
    assert not (cannot_fail and fallible), '%s is listed as an encoder that cannot fail but its value can fail' % spec['go']
    unmarshal = ['msgp::wrap(%s, &["%s"])' % (gen.dec(under, spec['rust_inner'], Slot.of('self.0')), spec['go'])]
    decode = fn_text("pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>", unmarshal)
    if cannot_fail:
        encode = fn_text('pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8>', ['let output = bytes;', expr], doc='EncodeMsg appends the encoding (it cannot fail)')
        wrapper = fn_text('pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>', ['Ok(self.encode_msg(bytes))'], doc='MarshalMsg implements msgp.Marshaler') + '\n' if spec.get('marshal_msg') else ''
        return 'impl %s {\n%s\n%s%s}\n' % (rust, encode, wrapper, decode)
    marshal = ['let output = bytes;', expr if fallible else 'Ok(%s)' % expr]
    return 'impl %s {\n%s\n%s}\n' % (rust, fn_text('pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>', marshal), decode)


def emit_alias(gen, spec):
    """Free functions for a source named type whose Rust side is a plain alias (an alias cannot carry methods)."""
    rust, under = spec['rust'], spec['under']
    prefix = snake(rust)
    expr, fallible = gen.enc(under, spec['rust_inner'], Val.reference('value'))
    unmarshal = ['msgp::wrap(%s, &["%s"])' % (gen.dec(under, spec['rust_inner'], Slot.reference('value')), spec['go'])]
    decode = fn_text("pub fn %s_unmarshal_msg<'a>(value: &mut %s, bytes: &'a [u8]) -> Result<&'a [u8]>" % (prefix, rust), unmarshal, 0)
    if spec['go'] in CANNOT_FAIL_ENCODERS:
        assert not fallible, '%s is listed as an encoder that cannot fail but its value can fail' % spec['go']
        encode = fn_text('pub fn %s_encode_msg(value: &%s, bytes: Vec<u8>) -> Vec<u8>' % (prefix, rust), ['let output = bytes;', expr], 0, doc='EncodeMsg appends the encoding (it cannot fail)')
        return encode + '\n' + decode
    marshal = ['let output = bytes;', expr if fallible else 'Ok(%s)' % expr]
    return fn_text('pub fn %s_marshal_msg(value: &%s, bytes: Vec<u8>) -> Result<Vec<u8>>' % (prefix, rust), marshal, 0) + '\n' + decode


def emit_type(gen, spec):
    kind = spec['kind']
    if kind == 'struct':
        return StructEmitter(gen, spec).emit()
    if kind == 'scalar':
        return emit_scalar(gen, spec)
    if kind == 'alias':
        return emit_alias(gen, spec)
    raise Manual('unknown model kind %s' % kind)


# --------------------------------------------------------------------------- files

def render_file(entry, tail):
    """Text of one generated file (LF); `tail` is the hand written part after the marker (including the marker line) or ''."""
    gen = Gen(entry)
    out = ['//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.\n'
           '//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.\n'
           '#![warn(unused_must_use)]\n']
    manual = list(entry.get('manual', []))
    blocks = []
    for spec in entry['types']:
        try:
            blocks.append(emit_type(gen, spec) + '\n')
        except Manual as why:
            manual.append([spec['go'], str(why)])
    if blocks or tail:
        out.extend('%s\n' % line for line in entry['uses'])
        out.append('\n')
    out.extend(blocks)
    for name, why in manual:
        out.append('// MANUAL(msgp_gen): %s: %s\n' % (name, why))
    text = ''.join(out).rstrip('\n') + '\n'
    if tail:
        text += '\n' + tail.rstrip('\n') + '\n'
    if entry.get('test_module'):
        text += '\n' + TEST_MODULE
    return text


def split_tail(text):
    """(generated part, hand written part from the marker line on) of the current content of a generated file."""
    if text.endswith(TEST_MODULE):
        text = text[:-len(TEST_MODULE)].rstrip('\n') + '\n'
    position = text.find(HAND_MARK)
    if position < 0:
        return text, ''
    return text[:position], text[position:]


def read_text(path):
    with open(path, 'rb') as handle:
        raw = handle.read().decode('utf8')
    return raw


def render_to_disk_form(entry, current):
    """The new content of a generated file, with the line endings (and the hand written tail) of the current file."""
    crlf = '\r\n' in current
    _, tail = split_tail(current.replace('\r\n', '\n'))
    text = render_file(entry, tail)
    return text.replace('\n', '\r\n') if crlf else text


def load_model():
    """The model; the structs and scalars of the files below CANNOT_FAIL_FILES join CANNOT_FAIL_ENCODERS."""
    with open(MODEL, encoding='utf8') as handle:
        model = json.load(handle)
    for path, entry in model.items():
        if path.startswith(CANNOT_FAIL_FILES):
            CANNOT_FAIL_ENCODERS.update(spec['go'] for spec in entry['types'] if spec['kind'] in ('struct', 'scalar'))
    return model


def dump_model(model):
    """One line per type spec: reviewable diffs without a 30k line file."""
    lines = ['{']
    paths = sorted(model)
    for path_index, path in enumerate(paths):
        entry = model[path]
        lines.append('%s: {' % json.dumps(path))
        for key in ('sources', 'uses', 'manual', 'go_types', 'rust_types', 'test_module'):
            lines.append('  %s: %s,' % (json.dumps(key), json.dumps(entry.get(key, []) if key in ('sources', 'uses', 'manual') else entry.get(key, False if key == 'test_module' else {}), sort_keys=True)))
        lines.append('  "types": [')
        lines.append(',\n'.join('    ' + json.dumps(spec, sort_keys=True) for spec in entry['types']))
        lines.append('  ]')
        lines.append('}' + (',' if path_index + 1 < len(paths) else ''))
    lines.append('}')
    return '\n'.join(lines) + '\n'


def check_or_write(write):
    model = load_model()
    changed = []
    for path, entry in sorted(model.items()):
        full = os.path.join(ROOT, path)
        current = read_text(full) if os.path.exists(full) else ''
        new = render_to_disk_form(entry, current)
        if new != current:
            changed.append(path)
            if write:
                with open(full, 'wb') as handle:
                    handle.write(new.encode('utf8'))
            else:
                diff = difflib.unified_diff(current.splitlines(), new.splitlines(), path, path + ' (regenerated)', lineterm='', n=1)
                print('\n'.join(list(diff)[:40]))
    return changed


def status(path):
    verified = {}
    if os.path.exists(VERIFIED):
        for line in open(VERIFIED, encoding='utf8'):
            if line.strip() and not line.startswith('#'):
                name, _, note = line.strip().partition(' ')
                verified[name] = note
    rows = []
    for file_path, entry in sorted(load_model().items()):
        gen = Gen(entry)
        for spec in entry['types']:
            try:
                emit_type(gen, spec)
                state = 'generated'
            except Manual as why:
                state = 'hand written: %s' % why
            name = spec['go']
            rows.append((file_path, name, 'verified' if name in verified else state, verified.get(name, '')))
        rows.extend((file_path, name, 'hand written', why) for name, why in entry.get('manual', []))
    with open(path, 'w', newline='\n') as handle:
        handle.write('# msgp codec status (generated by scripts/msgp_gen.py --status)\n\n| file | type | state | note |\n|---|---|---|---|\n')
        for row in rows:
            handle.write('| %s | %s | %s | %s |\n' % row)
    print('wrote', path, len(rows), 'rows')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--write', action='store_true')
    parser.add_argument('--extract', metavar='GO_SRC')
    parser.add_argument('--status', metavar='OUT')
    args = parser.parse_args()
    if args.extract:
        import msgp_extract
        msgp_extract.run(args.extract, MODEL, dump_model)
        return 0
    if args.status:
        status(args.status)
        return 0
    changed = check_or_write(write=args.write)
    if args.write:
        print('rewrote %d generated files' % len(changed))
        return 0
    if changed:
        print('FAIL: %d generated files differ from scripts/msgp_model.json: %s' % (len(changed), ', '.join(changed)))
        return 1
    print('ok: every generated msgp file matches the model')
    return 0


if __name__ == '__main__':
    sys.exit(main())
