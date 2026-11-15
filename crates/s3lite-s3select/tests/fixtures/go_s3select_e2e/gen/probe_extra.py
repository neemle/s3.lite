"""Round 3 additions of the select probe: tiny / rich JSON inputs, compressed garbage of every codec, request XML edge cases."""
import base64
import bz2
import gzip
import json
import os

CSV = b'a,b,c\n1,2,x\n3,4,y\n5,,z\n"q,1",7,"he said ""hi"""\n'


def _flip(b, i):
    return b[:i] + bytes([b[i] ^ 0x5a]) + b[i + 1:]


def objects():
    g = gzip.compress(CSV)
    o = {
        'b1.json': b':', 'b1n.json': b'1', 'b1x.json': b'x', 'b2.json': b'12', 'b2x.json': b'xy', 'ws.json': b' 1', 'nl.json': b'1\n',
        'str1.json': b'"s"', 'obj1.json': b'{', 'arr1.json': b'[', 'tf.json': b'true false null', 'neg.json': b'-1 -2 -',
        'html.json': b'{"a":"<b>&amp;","k<>&":1,"u":"\\u2028\\u2029","arr":["<",1.5,{"x":"&"}],"e":1e300,"f":0.000001,"g":1e-7,"h":123456789012}\n',
        'arr_only.json': b'{"arr":[1,2,{"d":"x<"}],"n":1.25,"s":"v"}\n',
        'arr2.json': b'{"arr":[1,2.5,"s",null,true,[1,[2]]],"n":1}\n',
        'badutf.json': b'{"a":"\xff\xfe"}\n',
        'empty.gz': b'', 'hdr10.gz': gzip.compress(b'')[:10], 'short.gz': b'\x1f\x8b\x08',
        'badcrc.csv.gz': g[:-8] + b'\x00\x00\x00\x00' + g[-4:],
        'badlen.csv.gz': g[:-4] + b'\x01\x00\x00\x00',
        'multi.csv.gz': gzip.compress(b'a,b\n1,2\n') + gzip.compress(b'3,4\n'),
        'trailing.csv.gz': g + b'xx',
        'nocrc.csv.gz': g[:-8],
        'flip.csv.gz': _flip(g, 20),
        'garbage.zst': b'not zstd at all', 'garbage.bz2': b'BZnot bzip2', 'bzh.bz2': b'BZh', 'bzh9.bz2': b'BZh9', 'bzx.bz2': b'BXh9',
        'empty.bz2': b'', 'trunc.csv.bz2': bz2.compress(CSV)[:-12], 'flip.csv.bz2': _flip(bz2.compress(CSV), 30),
        'garbage.lz4': b'not lz4 at all..', 'garbage.s2': b'not s2 at all....',
    }
    try:
        with open(os.path.join(os.path.dirname(__file__), 'blobs.json')) as f:
            for k, v in json.load(f).items():
                o[k] = base64.b64decode(v)
    except FileNotFoundError:
        pass
    return o


def cases(add):
    for k in ['b1.json', 'b1n.json', 'b1x.json', 'b2.json', 'b2x.json', 'ws.json', 'nl.json', 'str1.json', 'obj1.json', 'arr1.json', 'tf.json', 'neg.json']:
        for ty in ('LINES', 'DOCUMENT'):
            add(f'tiny_{ty}_{k}', inp=f'<JSON><Type>{ty}</Type></JSON>', outp='<JSON/>', key=k)
            add(f'tinyc_{ty}_{k}', inp=f'<JSON><Type>{ty}</Type></JSON>', outp='<CSV/>', key=k)
    for k in ['html.json', 'arr_only.json', 'arr2.json', 'badutf.json']:
        for ty in ('LINES', 'DOCUMENT'):
            for oi, outp in enumerate(['<JSON/>', '<CSV/>']):
                add(f'rich_{ty}_{k}_{oi}', inp=f'<JSON><Type>{ty}</Type></JSON>', outp=outp, key=k, expr='select * from s3object s')
                add(f'richc_{ty}_{k}_{oi}', inp=f'<JSON><Type>{ty}</Type></JSON>', outp=outp, key=k, expr='select s.arr, s.n from s3object s')
                add(f'richd_{ty}_{k}_{oi}', inp=f'<JSON><Type>{ty}</Type></JSON>', outp=outp, key=k, expr='select s.a, s.u, s.e, s.f, s.g, s.h from s3object s')
    for comp, ks in [
        ('GZIP', ['empty.gz', 'hdr10.gz', 'short.gz', 'badcrc.csv.gz', 'badlen.csv.gz', 'multi.csv.gz', 'trailing.csv.gz', 'nocrc.csv.gz', 'flip.csv.gz', 'garbage.gz', 'data.csv.gz', 'trunc.csv.gz', 'basic.csv']),
        ('BZIP2', ['garbage.bz2', 'bzh.bz2', 'bzh9.bz2', 'bzx.bz2', 'empty.bz2', 'trunc.csv.bz2', 'flip.csv.bz2', 'data.csv.bz2', 'garbage.gz', 'basic.csv']),
        ('ZSTD', ['garbage.zst', 'data.csv.zst', 'trunc.csv.zst', 'trunc5.csv.zst', 'magic.csv.zst', 'flip.csv.zst', 'flipcrc.csv.zst', 'basic.csv', 'empty.csv']),
        ('LZ4', ['garbage.lz4', 'data.csv.lz4', 'trunc.csv.lz4', 'magic.csv.lz4', 'flip.csv.lz4', 'basic.csv', 'empty.csv']),
        ('S2', ['garbage.s2', 'data.csv.s2', 'trunc.csv.s2', 'magic.csv.s2', 'flip.csv.s2', 'data.csv.snappy', 'basic.csv', 'empty.csv']),
        ('SNAPPY', ['garbage.s2', 'data.csv.snappy', 'trunc.csv.snappy', 'flip.csv.snappy', 'data.csv.s2', 'basic.csv', 'empty.csv']),
    ]:
        for k in ks:
            for hdr in ('USE', 'NONE'):
                add(f'z_{comp}_{k}_{hdr}', comp=comp, key=k, inp=f'<CSV><FileHeaderInfo>{hdr}</FileHeaderInfo></CSV>')
            add(f'zj_{comp}_{k}', comp=comp, key=k, inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>')
            add(f'zd_{comp}_{k}', comp=comp, key=k, inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<JSON/>')
    # request XML: repeated elements, entities, whitespace, numbers
    for i, extra in enumerate([
        '<ExpressionType>SQL</ExpressionType>', '<ExpressionType>bogus</ExpressionType>', '<RequestProgress><Enabled>true</Enabled></RequestProgress>',
        '<RequestProgress><Enabled>x</Enabled></RequestProgress>', '<RequestProgress><Enabled> true </Enabled></RequestProgress>',
        '<ScanRange><Start>1</Start></ScanRange><ScanRange><End>9</End></ScanRange>', '<ScanRange><Start>1</Start><Start>2</Start></ScanRange>',
        '<ScanRange><Start> 5 </Start></ScanRange>', '<ScanRange><Start>+5</Start></ScanRange>', '<ScanRange><Start>1e3</Start></ScanRange>',
        '<ScanRange><Start>18446744073709551615</Start></ScanRange>', '<ScanRange><Start>18446744073709551616</Start></ScanRange>',
        '<ScanRange><Start></Start></ScanRange>', '<ScanRange><Start/></ScanRange>', '<ScanRange/>', '<ScanRange><End>-0</End></ScanRange>',
        '<ScanRange><Start>0x10</Start></ScanRange>', '<ScanRange><Start>1_0</Start></ScanRange>', '<ScanRange><Start>1</Start>x<End>2</End></ScanRange>',
        '<!-- c --><Unknown><Nested>1</Nested></Unknown>', '<![CDATA[x]]>', 'text&amp;more', '&unknown;', '&#65;', '&#x41;', '&#xZZ;', '&#;', '&amp', '&',
        '<InputSerialization><CSV/></InputSerialization>', '<OutputSerialization><JSON/></OutputSerialization>',
        '<InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization>', '<Expression>select count(*) from s3object</Expression>',
    ]):
        add(f'xml3_{i:02d}', extra=extra, key='basic.csv')
    req = 'SelectObjectContentRequest'
    ok_tail = '<ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization>'
    for i, raw in enumerate([
        f'<{req}><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></{req}>',
        f'<{req}><Expression>select * from s3object&amp;x</Expression>{ok_tail}</{req}>',
        f'<{req}><Expression>select * from s3object</Expression>{ok_tail}</{req}><trailing garbage',
        f'<?xml version="1.0" encoding="ISO-8859-1"?><{req}/>', f'<?xml version="2.0"?><{req}/>',
        f'<{req} xmlns:a="u" a:x="1"><a:Expression>select 1 from s3object</a:Expression></{req}>',
        f'<{req} xmlns="urn:x"><Expression>select * from s3object</Expression>{ok_tail}</{req}>',
        f'<a:{req} xmlns:a="u"><Expression>x</Expression></a:{req}>',
        f'<{req}><Expression>x</Expression></{req}></x>',
        f'﻿<{req}><Expression>x</Expression></{req}>',
        f'<{req} a="1" b=\'2\'><Expression>select * from s3object</Expression>{ok_tail}</{req}>',
        f'<{req} a=1><Expression>x</Expression></{req}>',
        f'<{req} a><Expression>x</Expression></{req}>',
        f'<{req}><Expression>x</Expression><', f'<{req}><Expression>x</Expression></{req}',
        f'<!DOCTYPE x [<!ENTITY a "b">]><{req}><Expression>&a;</Expression></{req}>',
        f'<{req}><Expression>\x01</Expression></{req}>', '<1a/>', '<a b=">/>', '<a><b></a>', '<a></b>',
        f'<{req}><Expression>select * from s3object</Expression>{ok_tail}<Expression>select 1 from s3object</Expression></{req}>',
        f'<{req}><Expression>select * from s3object</Expression>{ok_tail}<InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization></{req}>',
        f'<{req}><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></{req}>',
        f'<{req}><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo><FileHeaderInfo>NONE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></{req}>',
        f'<{req}><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FieldDelimiter>\t</FieldDelimiter></CSV></InputSerialization><OutputSerialization><CSV><RecordDelimiter>\r\n</RecordDelimiter></CSV></OutputSerialization></{req}>',
    ]):
        add(f'xml3raw_{i:02d}', raw=raw, key='basic.csv')
