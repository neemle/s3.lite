"""Round 4 additions of the select probe (DOS-83, the deterministic leftovers of round 3): corrupt deflate / bzip2 / zstd / lz4
streams of every shape (flips and cuts at a spread of offsets, hand made deflate errors), and invalid UTF-8 inside JSON."""
import base64
import bz2
import json
import os
import struct
import zlib

_WORDS = [b'alpha', b'beta', b'gamma', b'delta', b'eps', b'zeta', b'eta', b'theta']


def rows(n, seed=0):
    return b'a,b,c\n' + b''.join(b'%d,%s,%d\n' % (i % 64, _WORDS[(i // 3 + i % 5) % 8], (i * 7) % 8) for i in range(n))


def _flip(b, i):
    return b[:i] + bytes([b[i] ^ 0x5a]) + b[i + 1:]


def _gz(raw_deflate, data):
    return b'\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03' + raw_deflate + struct.pack('<II', zlib.crc32(data), len(data) & 0xffffffff)


def _deflate(data, level=6, strategy=zlib.Z_DEFAULT_STRATEGY, flush_every=0):
    c = zlib.compressobj(level, zlib.DEFLATED, -15, 9, strategy)
    if not flush_every:
        return c.compress(data) + c.flush()
    out = b''
    for i in range(0, len(data), flush_every):
        out += c.compress(data[i:i + flush_every]) + c.flush(zlib.Z_FULL_FLUSH)
    return out + c.flush()


class BW:
    """LSB first bit writer of deflate; huffman codes are packed MSB first."""

    def __init__(self):
        self.v, self.n = 0, 0

    def bits(self, val, n):
        self.v |= val << self.n
        self.n += n
        return self

    def huff(self, code, n):
        for i in range(n - 1, -1, -1):
            self.bits((code >> i) & 1, 1)
        return self

    def data(self):
        return self.v.to_bytes((self.n + 7) // 8, 'little')


def _fixed_lit(bw, c):
    return bw.huff(0x30 + c, 8) if c < 144 else bw.huff(0x190 + c - 144, 9)


def _crafted():
    o = {}
    # block type 3
    o['fl_btype3'] = BW().bits(1, 1).bits(3, 2).data()
    # stored: LEN / NLEN mismatch, short data, no final block
    o['fl_stored_nlen'] = b'\x01' + struct.pack('<HH', 5, 0) + b'hello'
    o['fl_stored_short'] = b'\x01' + struct.pack('<HH', 5, 0xfffa) + b'hel'
    o['fl_stored_nofinal'] = b'\x00' + struct.pack('<HH', 3, 0xfffc) + b'a,b'
    o['fl_stored_hdr_cut'] = b'\x01\x05'
    o['fl_stored_ok'] = b'\x01' + struct.pack('<HH', 4, 0xfffb) + b'a,b\n'
    # fixed huffman: a distance that reaches before the start, symbol 286 / 287, distance symbol 30 / 31
    b = BW().bits(1, 1).bits(1, 2)
    _fixed_lit(b, 0x61)
    b.huff(1, 7).huff(10, 5).bits(0, 4)  # length 3, distance 33 (history is 1 byte)
    b.huff(0, 7)
    o['fl_fixed_far'] = b.data()
    b = BW().bits(1, 1).bits(1, 2)
    _fixed_lit(b, 0x61)
    b.huff(0xc0 + 6, 8)  # symbol 286
    o['fl_fixed_sym286'] = b.data()
    b = BW().bits(1, 1).bits(1, 2)
    _fixed_lit(b, 0x61)
    b.huff(1, 7).huff(30, 5)  # distance symbol 30
    o['fl_fixed_dist30'] = b.data()
    b = BW().bits(1, 1).bits(1, 2)
    _fixed_lit(b, 0x61)
    _fixed_lit(b, 0x2c)
    _fixed_lit(b, 0x62)
    b.huff(0, 7)
    o['fl_fixed_ok'] = b.data()
    b = BW().bits(1, 1).bits(1, 2)
    _fixed_lit(b, 0x61)
    o['fl_fixed_cut'] = b.data()
    # dynamic: oversubscribed code length code, too many literal / distance codes, repeat code with no previous length, incomplete
    o['fl_dyn_over'] = BW().bits(1, 1).bits(2, 2).bits(0, 5).bits(0, 5).bits(0, 4).bits(1, 3).bits(1, 3).bits(1, 3).bits(1, 3).data()
    o['fl_dyn_hlit'] = BW().bits(1, 1).bits(2, 2).bits(31, 5).bits(0, 5).bits(0, 4).data() + b'\x00' * 8
    o['fl_dyn_hdist'] = BW().bits(1, 1).bits(2, 2).bits(0, 5).bits(31, 5).bits(0, 4).data() + b'\x00' * 8
    # code length codes: 16 -> '1', 0 -> '0' (lengths of 16, 17, 18, 0 are 1, 0, 0, 1); the first symbol read is 16
    o['fl_dyn_rep16'] = BW().bits(1, 1).bits(2, 2).bits(0, 5).bits(0, 5).bits(0, 4).bits(1, 3).bits(0, 3).bits(0, 3).bits(1, 3).bits(1, 1).bits(0, 2).data() + b'\x00' * 4
    o['fl_dyn_incomplete'] = BW().bits(1, 1).bits(2, 2).bits(0, 5).bits(0, 5).bits(0, 4).bits(2, 3).bits(0, 3).bits(0, 3).bits(0, 3).data() + b'\x00' * 8
    o['fl_dyn_cut'] = BW().bits(1, 1).bits(2, 2).bits(0, 5).bits(0, 5).data()
    o['fl_empty'] = b''
    # a good block followed by garbage after the final block's trailer is the trailing.csv.gz case of round 3
    return o


def objects():
    o = {}
    csv_s = rows(30, 1)
    csv_d = rows(300, 2)
    fx = {
        'fix': (csv_s, _deflate(csv_s, 9, zlib.Z_FIXED)),
        'dyn': (csv_d, _deflate(csv_d)),
        'sto': (rows(100, 3), _deflate(rows(100, 3), 0)),
        'fls': (rows(200, 4), _deflate(rows(200, 4), 6, zlib.Z_DEFAULT_STRATEGY, 700)),
        'big': (rows(100000), _deflate(rows(100000))),
    }
    for k, (data, dfl) in fx.items():
        g = _gz(dfl, data)
        o[f'g_{k}.csv.gz'] = g
        n = len(dfl)
        pos = sorted({10 + i for i in (0, 1, 2, 3, 4, 6, 9, 14)} | {10 + n * j // 8 for j in range(1, 8)} | {10 + n - d for d in (1, 2, 3, 4, 6)})
        for p in pos:
            if p < len(g) - 8:
                o[f'g_{k}_flip{p}.csv.gz'] = _flip(g, p)
        for c in sorted({11, 12, 14, 10 + n // 4, 10 + n // 2, 10 + n - 4, 10 + n - 1, 10 + n, 10 + n + 3}):
            if c < len(g):
                o[f'g_{k}_cut{c}.csv.gz'] = g[:c]
    for k, d in _crafted().items():
        o[f'{k}.gz'] = _gz(d, b'a,b\n1,2\n')
    # bzip2
    big = rows(9000, 5)
    b1 = bz2.compress(rows(40, 6), 1)
    b3 = bz2.compress(big, 1)
    for name, b in (('s', b1), ('m', b3)):
        o[f'b_{name}.csv.bz2'] = b
        n = len(b)
        pos = sorted({4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 20, 24, 30, 40, 60} | {n * j // 10 for j in range(1, 10)} | {n - d for d in range(1, 11)})
        for p in pos:
            if 0 <= p < n:
                o[f'b_{name}_flip{p}.csv.bz2'] = _flip(b, p)
        for c in sorted({1, 3, 4, 5, 8, 10, 14, 20, 40, n // 4, n // 2, n * 3 // 4, n - 12, n - 10, n - 6, n - 5, n - 4, n - 2, n - 1}):
            if 0 < c < n:
                o[f'b_{name}_cut{c}.csv.bz2'] = b[:c]
    o['b_two.csv.bz2'] = bz2.compress(rows(20, 7)) + bz2.compress(rows(20, 8))
    o['b_trail0.csv.bz2'] = bz2.compress(rows(20, 7)) + b'\x00\x00\x00\x00'
    o['b_trail2.csv.bz2'] = bz2.compress(rows(20, 7)) + b'BZ'
    o['b_trailjunk.csv.bz2'] = bz2.compress(rows(20, 7)) + b'junkjunk'
    o['b_trailmagic.csv.bz2'] = bz2.compress(rows(20, 7)) + b'BZh9'
    o['b_trailhdr.csv.bz2'] = bz2.compress(rows(20, 7)) + bz2.compress(b'')
    o['b_empty.csv.bz2'] = bz2.compress(b'')
    o['b_lvl9.csv.bz2'] = bz2.compress(rows(200, 9), 9)
    for k, v in _bad_utf8().items():
        o[k] = v
    try:
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'blobs.json')) as f:
            for k, v in json.load(f).items():
                o.setdefault(k, base64.b64decode(v))
    except FileNotFoundError:
        pass
    return o


def _bad_utf8():
    return {
        'u1.json': b'{"a":"\xff\xfe","b":"ok"}\n',
        'u2.json': b'{"a":"x\xc3","b":"y"}\n',
        'u3.json': b'{"a":"\xc0\xaf","b":1}\n',
        'u4.json': b'{"a":"\xed\xa0\x80","b":1}\n',
        'u5.json': b'{"\xff":1,"k":"v"}\n',
        'u6.json': b'{"a":{"b":"\xe2\x82"},"c":["\xf0\x9f","z"]}\n',
        'u7.json': b'{"a":"\\ud800","b":"\\udc00x","c":"\\ud83d\\ude00","d":"\\ud83dx"}\n',
        'u8.json': b'{"a":"\x80\x81\x82abc\xff","b":"b"}\n',
        'u9.json': b'{"a":"caf\xe9","b":"\xe9t\xe9"}\n',
        'u10.json': b'{"a":"\xf4\x90\x80\x80","b":"\xf8\x88\x80\x80\x80"}\n',
        'u11.json': b'["\xff","a"]\n',
        'u12.json': b'{"a":"\xff"}\n{"a":"b"}\n{"a":"\xfe\xfe"}\n',
        'u13.json': b'{"a":"x\xe2\x82\xacy\xff\xe2\x82\xac"}\n',
    }


_QUERIES = [
    'select * from s3object s', 'select s.a from s3object s', 'select char_length(s.a) from s3object s',
    'select lower(s.a), upper(s.a) from s3object s', "select s.a from s3object s where s.a = 'x'", "select s.a || 'z' from s3object s",
    'select substring(s.a, 1, 2) from s3object s', "select s.a from s3object s where s.a like '%b'", 'select trim(s.a) from s3object s',
    'select cast(s.a as string) from s3object s', 'select count(*), min(s.a), max(s.a) from s3object s', 'select s.a from s3object s where s.a < s.b',
]


def _esc(q):
    return q.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')


def cases(add):
    names = _bad_utf8()
    for k in names:
        for i, q in enumerate(_QUERIES):
            add(f'uq_{k}_{i:02d}', inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>', key=k, expr=_esc(q))
        for i in (0, 1, 2, 9, 10):
            add(f'uqc_{k}_{i:02d}', inp='<JSON><Type>LINES</Type></JSON>', outp='<CSV/>', key=k, expr=_esc(_QUERIES[i]))
        add(f'uqd_{k}', inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<JSON/>', key=k, expr='select * from s3object s')
        add(f'uqdc_{k}', inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<CSV/>', key=k, expr='select * from s3object s')
    for k in sorted(objects()):
        comp = _codec(k)
        if comp is None:
            continue
        q = _SPARSE if k.startswith(('g_big', 'zbig', 'lbig', 'lbck', 'lncs', 'b_m')) else 'select * from s3object'
        add(f'zl_{comp}_{k}', comp=comp, key=k, inp='<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>', expr=q)
        if '.flip' not in k or zlib.crc32(k.encode()) % 4 == 0:
            add(f'zlj_{comp}_{k}', comp=comp, key=k, inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<JSON/>')


# every 64th record: a big object that decodes fully still has a small answer
_SPARSE = "select s.b from s3object s where s.a = '0'"
_PREFIX = {
    'GZIP': ('g_', 'fl_'),
    'BZIP2': ('b_',),
    'ZSTD': ('zbig', 'zsmall', 'zncrc', 'znoise', 'zrle', 'ztwo', 'zskip', 'ztrail', 'zbest'),
    'LZ4': ('lbig', 'lbck', 'lncs', 'lsize', 'lsmall', 'ltwo', 'lnoise', 'lskip', 'ltrail', 'lhc', 'llegacy'),
}


def _codec(k):
    for comp, ps in _PREFIX.items():
        if k.startswith(ps):
            return comp
    return None
