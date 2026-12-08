#!/usr/bin/env python3
"""S3 Select error/behaviour differential: the same SelectObjectContent requests against two servers (Go oracle, Rust).

usage: select_probe.py <go_endpoint> <rust_endpoint> [filter]
Signed with botocore SigV4 (minioadmin/minioadmin). Compares HTTP status, content type and the decoded event stream
(Records payloads concatenated, Stats / Progress / End, Error headers) or the XML error body (Code, Message).
"""
import sys, io, gzip, bz2, struct, json, re, zlib, urllib.parse, os, base64
import urllib3
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

CREDS = Credentials('minioadmin', 'minioadmin')
http = urllib3.PoolManager(retries=False, timeout=urllib3.Timeout(connect=10, read=60))
BUCKET = 'sel2'


def call(ep, method, path, query='', body=b'', headers=None):
    url = f'{ep}{path}' + (f'?{query}' if query else '')
    h = dict(headers or {})
    req = AWSRequest(method=method, url=url, data=body, headers=h)
    req.headers['x-amz-content-sha256'] = __import__('hashlib').sha256(body).hexdigest()
    SigV4Auth(CREDS, 's3', 'us-east-1').add_auth(req)
    r = http.request(method, url, body=body, headers=dict(req.headers.items()), preload_content=True)
    return r.status, dict(r.headers), r.data


def decode_events(b):
    out, i = [], 0
    while i < len(b):
        if i + 12 > len(b):
            out.append(('TRUNCATED', {}, b[i:])); break
        total, hl, pcrc = struct.unpack('>III', b[i:i + 12])
        if zlib.crc32(b[i:i + 8]) != pcrc:
            out.append(('BADPRELUDECRC', {}, b'')); break
        hb = b[i + 12:i + 12 + hl]
        payload = b[i + 12 + hl:i + total - 4]
        if zlib.crc32(b[i:i + total - 4]) != struct.unpack('>I', b[i + total - 4:i + total])[0]:
            out.append(('BADMSGCRC', {}, b'')); break
        hd, j = {}, 0
        while j < len(hb):
            n = hb[j]; k = hb[j + 1:j + 1 + n].decode(); j += 1 + n
            t = hb[j]; j += 1
            if t == 7:
                l = struct.unpack('>H', hb[j:j + 2])[0]; v = hb[j + 2:j + 2 + l].decode(); j += 2 + l
            else:
                v = f'<type{t}>'; break
            hd[k] = v
        out.append((hd.get(':message-type', '?') + '/' + hd.get(':event-type', hd.get(':error-code', '')), hd, payload))
        i += total
    return out


def norm_events(evs):
    res, rec = [], b''
    for name, hd, payload in evs:
        if name.endswith('/Records'):
            rec += payload; continue
        if rec:
            res.append(('Records', rec.decode('utf-8', 'replace'))); rec = b''
        if name.endswith('/Cont') or name.endswith('/Progress'):
            continue
        if name.endswith('/Stats'):
            res.append(('Stats', re.sub(r'\s+', '', payload.decode())))
        elif name.startswith('error/'):
            res.append(('Error', hd.get(':error-code'), hd.get(':error-message')))
        else:
            res.append((name, payload.decode('utf-8', 'replace')))
    if rec:
        res.append(('Records', rec.decode('utf-8', 'replace')))
    return res


def summarize(status, hdrs, data):
    if status == 200:
        try:
            return ('200', norm_events(decode_events(data)))
        except Exception as e:
            return ('200', 'DECODEERR ' + repr(e))
    m = re.search(rb'<Code>(.*?)</Code>', data, re.S)
    msg = re.search(rb'<Message>(.*?)</Message>', data, re.S)
    return (str(status), (m.group(1).decode() if m else data[:120].decode('utf-8', 'replace')), (msg.group(1).decode() if msg else ''))


def xml_req(expr='select * from s3object', etype='SQL', inp='<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>', outp='<CSV/>',
            comp=None, extra='', progress=False, scan=None, raw=None):
    if raw is not None:
        return raw.encode()
    s = '<?xml version="1.0" encoding="UTF-8"?><SelectObjectContentRequest xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
    if expr is not None:
        s += f'<Expression>{expr}</Expression>'
    if etype is not None:
        s += f'<ExpressionType>{etype}</ExpressionType>'
    if inp is not None:
        c = f'<CompressionType>{comp}</CompressionType>' if comp else ''
        s += f'<InputSerialization>{c}{inp}</InputSerialization>'
    if outp is not None:
        s += f'<OutputSerialization>{outp}</OutputSerialization>'
    if progress:
        s += '<RequestProgress><Enabled>true</Enabled></RequestProgress>'
    if scan:
        s += f'<ScanRange>{scan}</ScanRange>'
    s += extra + '</SelectObjectContentRequest>'
    return s.encode()


def esc(q):
    return q.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')


CSV = b'a,b,c\n1,2,x\n3,4,y\n5,,z\n"q,1",7,"he said ""hi"""\n'
OBJECTS = {
    'basic.csv': CSV,
    'nohdr.csv': b'1,2,3\n4,5,6\n',
    'semi.csv': b'a;b\n1;2\n',
    'crlf.csv': b'a,b\r\n1,2\r\n3,4\r\n',
    'comments.csv': b'#c1\na,b\n1,2\n#c2\n3,4\n',
    'badquote.csv': b'a,b\n"x,1\n2,3\n',
    'badquote2.csv': b'a,b\nx"y,1\n',
    'dupcols.csv': b'a,a,b\n1,2,3\n',
    'empty.csv': b'',
    'onlyhdr.csv': b'a,b\n',
    'ragged.csv': b'a,b,c\n1,2\n1,2,3,4\n',
    'utf8bad.csv': b'a,b\n\xff\xfe,1\n',
    'bom.csv': b'\xef\xbb\xbfa,b\n1,2\n',
    'longline.csv': b'a,b\n' + b'x' * (1024 * 1024 + 10) + b',1\n',
    'big.csv': b'a,b\n' + b''.join(b'%d,%d\n' % (i, i * 2) for i in range(5000)),
    'num.csv': b'a,b\n10,2.5\n-3,1e3\n007,abc\n,\n9999999999999999999999,0.1\n',
    'ts.csv': b'a\n2020-01-02T03:04:05Z\n2021-12-31\nnotadate\n',
    'doc.json': b'{"a":1,"b":{"c":[1,2,{"d":"x"}]},"e":null,"f":true,"g":"str","h":1.5e2}',
    'lines.json': b'{"a":1,"b":"x"}\n{"a":2,"b":"y"}\n{"a":3}\n',
    'arr.json': b'[{"a":1},{"a":2}]',
    'badjson.json': b'{"a":1,}',
    'badjson2.json': b'{"a":1}\n{bad}\n',
    'trunc.json': b'{"a":',
    'nested.json': b'{"a":{"b":{"c":[{"d":1},{"d":2}]}},"arr":[1,2,3],"s":"text","n":null}',
    'bigjson.json': b'{"a":"' + b'x' * (1024 * 1024 + 10) + b'"}',
    'scalar.json': b'1 2 3',
    'empty.json': b'',
    'big.json': b''.join(b'{"id":%d,"v":"s%d"}\n' % (i, i) for i in range(3000)),
    'data.csv.gz': gzip.compress(CSV),
    'data.csv.bz2': bz2.compress(CSV),
    'trunc.csv.gz': gzip.compress(CSV)[:-9],
    'garbage.gz': b'not gzip at all',
    'garbage.parquet': b'PAR1garbagePAR1',
    'plain.txt': b'hello world\n',
}

import probe_extra
import probe_left
OBJECTS.update(probe_extra.objects())
OBJECTS.update(probe_left.objects())

Q = []


def add(name, **kw):
    Q.append((name, kw))


def build_cases():
    # parser / analysis
    for i, q in enumerate([
        'select * from s3object', 'select a, b from s3object', 'select s.a from s3object s where s.a > 1',
        'select count(*) from s3object', 'select sum(a), avg(b), min(a), max(b) from s3object', 'select a+b, a-b, a*b, a/b, a%b from s3object',
        'select a/0 from s3object', 'select 1/0 from s3object', 'select cast(a as int) from s3object', 'select cast(c as int) from s3object',
        'select cast(a as float), cast(a as decimal), cast(a as bool), cast(a as string), cast(a as timestamp) from s3object',
        'select cast(c as bool) from s3object', 'select cast(c as timestamp) from s3object', 'select cast(a as numeric) from s3object',
        'select substring(c, 2) from s3object', 'select substring(c from 0) from s3object', 'select substring(c, 1, -1) from s3object',
        'select substring(a, 1, 1) from s3object', 'select substring(c for 1) from s3object',
        'select trim(c), trim(both from c), trim(leading from c), trim(trailing from c) from s3object', 'select trim(both a from c) from s3object',
        'select lower(c), upper(c), char_length(c), character_length(c) from s3object', 'select char_length(a) from s3object',
        'select c from s3object where c like \'%x%\'', 'select c from s3object where c like \'_\' escape \'ab\'', 'select c from s3object where c like 1',
        'select c from s3object where c like \'a\' escape 1', 'select c from s3object where a like \'1\'',
        'select a from s3object where a in (1, 3)', 'select a from s3object where a in (1, \'x\')', 'select a from s3object where a between 1 and 3',
        'select a from s3object where a between \'a\' and 3', 'select a from s3object where a = \'1\'', 'select a from s3object where a > \'1\'',
        'select a from s3object where not a', 'select a from s3object where a and b', 'select a from s3object where a or b',
        'select a from s3object where c is null', 'select a from s3object where b is not null', 'select a from s3object where b is missing',
        'select a from s3object where b is not missing', 'select coalesce(b, \'z\'), nullif(a, 1) from s3object', 'select coalesce() from s3object',
        'select nullif(a) from s3object', 'select utcnow() from s3object limit 0', 'select to_string(a) from s3object', 'select to_string(a, \'yyyy\') from s3object',
        'select to_timestamp(c) from s3object', 'select to_timestamp(a) from s3object', 'select extract(year from a) from s3object',
        'select extract(year from cast(\'2020-01-02T03:04:05Z\' as timestamp)) from s3object limit 1',
        'select date_add(year, 1, cast(\'2020-01-02T03:04:05Z\' as timestamp)) from s3object limit 1', 'select date_add(year, a, a) from s3object',
        'select date_diff(day, cast(\'2020-01-02\' as timestamp), cast(\'2021-01-02\' as timestamp)) from s3object limit 1', 'select date_diff(day, a, b) from s3object',
        'select count(a) from s3object where count(a) > 1', 'select sum(c) from s3object', 'select avg(c) from s3object', 'select min(c), max(c) from s3object',
        'select count(*), a from s3object', 'select a from s3object limit 1', 'select a from s3object limit 0', 'select a from s3object limit 1.5',
        'select a from s3object limit \'x\'', 'select * from s3object s where s.a = 1', 'select s.* from s3object s', 'select a as x, b y from s3object',
        'select * from s3object[*]', 'select * from s3object[*].a', 'select a from s3object where a > 1 and b < 5 or c = \'x\'', 'select -a from s3object',
        'select -c from s3object', 'select a + c from s3object', 'select a || c from s3object', 'select \'abc\' from s3object limit 1', 'select 1.5 from s3object limit 1',
        'select _1, _2 from s3object', 'select s._1 from s3object s', 'select a from s3object where a = null', 'select [1,2] from s3object', 'select * from S3OBJECT',
        'select "a" from s3object', 'select "A" from s3object', 'select a from s3object where "b" = 2', 'SELECT\n a\nFROM\n s3object', 'select a from s3object;',
        'select a from', 'selec a from s3object', 'select', '', 'select a from s3object where', 'select count(*) from s3object where a', 'select a from s3object limit -1',
        'select cast(\'x\' as foo) from s3object', 'select * from other', 'select a from s3object order by a', 'select * from s3object where a > ',
        'select a,, b from s3object', 'select a b c from s3object', 'select a from s3object a b', 'select (a from s3object', 'select a from s3object where (a',
    ]):
        add(f'sql{i:03d}', expr=esc(q), inp='<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>', key='basic.csv')
        add(f'sqlnh{i:03d}', expr=esc(q), inp='<CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV>', key='num.csv')
        add(f'sqlj{i:03d}', expr=esc(q), inp='<JSON><Type>LINES</Type></JSON>', key='lines.json')
    # json evaluation
    for i, q in enumerate([
        'select s.b.c from s3object s', 'select s.b.c[2].d from s3object s', 'select s.b.c[*] from s3object s', 'select s.b.* from s3object s',
        'select s.e, s.f, s.g, s.h from s3object s', 'select s.e is null, s.zz is missing from s3object s', 'select * from s3object s where s.f',
        'select cast(s.g as int) from s3object s', 'select s.b.c[0] + 1 from s3object s', 'select s.a + s.g from s3object s', 'select s.b from s3object s',
        'select s.b.c[9] from s3object s', 'select count(*) from s3object[*].b.c[*] s', 'select s.d from s3object[*].b.c[2] s', 'select * from s3object[*].b.c[*] s',
        'select s from s3object s', 'select s.* from s3object s', 'select * from s3object s where s.b.c[1] = 2', 'select s.\'a\' from s3object s',
        'select s["a"] from s3object s', 'select s[\'b\'][\'c\'] from s3object s', 'select s.h * 2, s.h / 0 from s3object s', 'select s.a from s3object[*].b s',
    ]):
        add(f'jq{i:03d}', expr=esc(q), inp='<JSON><Type>DOCUMENT</Type></JSON>', key='doc.json', outp='<JSON/>')
        add(f'jqn{i:03d}', expr=esc(q), inp='<JSON><Type>DOCUMENT</Type></JSON>', key='nested.json', outp='<JSON/>')
    add('jexp1', expr='select * from s3object', inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>', key='exp.json')
    add('jexp2', expr='select s.a, s.c from s3object s', inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<JSON/>', key='exp.json')
    # request validation
    base = dict(key='basic.csv')
    add('req_noexpr', expr=None, **base)
    add('req_emptyexpr', expr='', **base)
    add('req_etype_none', etype=None, **base)
    add('req_etype_bad', etype='PQL', **base)
    add('req_etype_lower', etype='sql', **base)
    add('req_noinput', inp=None, **base)
    add('req_nooutput', outp=None, **base)
    add('req_both_input', inp='<CSV/><JSON><Type>LINES</Type></JSON>', **base)
    add('req_empty_input', inp='', **base)
    add('req_both_output', outp='<CSV/><JSON/>', **base)
    add('req_empty_output', outp='', **base)
    add('req_parquet_in', inp='<Parquet/>', **base)
    add('req_parquet_in_comp', inp='<Parquet/>', comp='GZIP', **base)
    add('req_parquet_garbage', inp='<Parquet/>', key='garbage.parquet')
    add('req_parquet_scan', inp='<Parquet/>', key='garbage.parquet', scan='<Start>1</Start>')
    add('req_unknown_elem', extra='<Foo>bar</Foo>', **base)
    add('req_unknown_in', inp='<CSV><Foo>1</Foo></CSV>', **base)
    add('req_unknown_out', outp='<CSV><Foo>1</Foo></CSV>', **base)
    add('req_bad_xml', raw='<SelectObjectContentRequest><Expression>', **base)
    add('req_not_xml', raw='hello', **base)
    add('req_empty_body', raw='', **base)
    add('req_wrong_root', raw='<Foo/>', **base)
    add('req_dup_expr', extra='<Expression>select 1 from s3object</Expression>', **base)
    add('req_progress', progress=True, **base)
    add('req_progress_big', progress=True, key='big.csv', expr='select count(*) from s3object')
    for c in ['NONE', 'GZIP', 'BZIP2', 'ZSTD', 'LZ4', 'SNAPPY', 'S2', 'gzip', 'DEFLATE', '', 'FOO']:
        add(f'comp_{c or "empty"}_plain', comp=c, key='basic.csv')
        add(f'comp_{c or "empty"}_gz', comp=c, key='data.csv.gz')
        add(f'comp_{c or "empty"}_bz2', comp=c, key='data.csv.bz2')
    add('comp_gz_trunc', comp='GZIP', key='trunc.csv.gz')
    add('comp_gz_garbage', comp='GZIP', key='garbage.gz')
    add('comp_bz2_garbage', comp='BZIP2', key='garbage.gz')
    add('comp_json_gz_garbage', comp='GZIP', inp='<JSON><Type>LINES</Type></JSON>', key='garbage.gz')
    # csv input options
    for i, opt in enumerate([
        '<FileHeaderInfo>NONE</FileHeaderInfo>', '<FileHeaderInfo>USE</FileHeaderInfo>', '<FileHeaderInfo>IGNORE</FileHeaderInfo>',
        '<FileHeaderInfo>use</FileHeaderInfo>', '<FileHeaderInfo>BOGUS</FileHeaderInfo>', '<FileHeaderInfo></FileHeaderInfo>',
        '<FieldDelimiter>;</FieldDelimiter>', '<FieldDelimiter>ab</FieldDelimiter>', '<FieldDelimiter></FieldDelimiter>', '<FieldDelimiter>\t</FieldDelimiter>',
        '<RecordDelimiter>\r\n</RecordDelimiter>', '<RecordDelimiter>;</RecordDelimiter>', '<RecordDelimiter>ab</RecordDelimiter>', '<RecordDelimiter></RecordDelimiter>',
        '<QuoteCharacter>\'</QuoteCharacter>', '<QuoteCharacter>ab</QuoteCharacter>', '<QuoteCharacter></QuoteCharacter>',
        '<QuoteEscapeCharacter>\\</QuoteEscapeCharacter>', '<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>', '<QuoteEscapeCharacter></QuoteEscapeCharacter>',
        '<Comments>#</Comments>', '<Comments>ab</Comments>', '<Comments></Comments>', '<AllowQuotedRecordDelimiter>TRUE</AllowQuotedRecordDelimiter>',
        '<AllowQuotedRecordDelimiter>false</AllowQuotedRecordDelimiter>', '<AllowQuotedRecordDelimiter>bogus</AllowQuotedRecordDelimiter>',
    ]):
        for key in ('basic.csv', 'semi.csv', 'crlf.csv', 'comments.csv'):
            add(f'csvin{i:02d}_{key}', inp=f'<CSV><FileHeaderInfo>USE</FileHeaderInfo>{opt}</CSV>' if 'FileHeaderInfo' not in opt else f'<CSV>{opt}</CSV>', key=key)
    for key in ['badquote.csv', 'badquote2.csv', 'dupcols.csv', 'empty.csv', 'onlyhdr.csv', 'ragged.csv', 'utf8bad.csv', 'bom.csv', 'longline.csv', 'num.csv', 'ts.csv', 'plain.txt']:
        for hdr in ('USE', 'NONE', 'IGNORE'):
            add(f'csvdata_{key}_{hdr}', inp=f'<CSV><FileHeaderInfo>{hdr}</FileHeaderInfo></CSV>', key=key, expr='select * from s3object')
        add(f'csvdata_{key}_cnt', inp='<CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV>', key=key, expr='select count(*) from s3object')
        add(f'csvdata_{key}_col', inp='<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>', key=key, expr='select a, b from s3object')
        add(f'csvdata_{key}_ts', inp='<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>', key=key, expr='select cast(a as timestamp) from s3object')
    # json input
    for ty in ('DOCUMENT', 'LINES', 'document', 'lines', 'BOGUS', ''):
        for key in ('doc.json', 'lines.json', 'arr.json', 'badjson.json', 'badjson2.json', 'trunc.json', 'nested.json', 'bigjson.json', 'scalar.json', 'empty.json', 'basic.csv'):
            add(f'jsonin_{ty or "empty"}_{key}', inp=f'<JSON><Type>{ty}</Type></JSON>', key=key, outp='<JSON/>')
    add('jsonin_notype', inp='<JSON/>', key='lines.json', outp='<JSON/>')
    add('jsonin_unknown', inp='<JSON><Type>LINES</Type><Foo>1</Foo></JSON>', key='lines.json', outp='<JSON/>')
    # output options
    for i, opt in enumerate([
        '<CSV/>', '<CSV><QuoteFields>ALWAYS</QuoteFields></CSV>', '<CSV><QuoteFields>ASNEEDED</QuoteFields></CSV>', '<CSV><QuoteFields>always</QuoteFields></CSV>',
        '<CSV><QuoteFields>BOGUS</QuoteFields></CSV>', '<CSV><QuoteFields></QuoteFields></CSV>', '<CSV><RecordDelimiter>;</RecordDelimiter></CSV>',
        '<CSV><RecordDelimiter>ab</RecordDelimiter></CSV>', '<CSV><RecordDelimiter></RecordDelimiter></CSV>', '<CSV><FieldDelimiter>|</FieldDelimiter></CSV>',
        '<CSV><FieldDelimiter>ab</FieldDelimiter></CSV>', '<CSV><FieldDelimiter></FieldDelimiter></CSV>', '<CSV><QuoteCharacter>\'</QuoteCharacter></CSV>',
        '<CSV><QuoteCharacter>ab</QuoteCharacter></CSV>', '<CSV><QuoteCharacter></QuoteCharacter></CSV>', '<CSV><QuoteEscapeCharacter>\\</QuoteEscapeCharacter></CSV>',
        '<CSV><QuoteEscapeCharacter>ab</QuoteEscapeCharacter></CSV>', '<CSV><Foo>1</Foo></CSV>', '<JSON/>', '<JSON><RecordDelimiter>;</RecordDelimiter></JSON>',
        '<JSON><RecordDelimiter>ab</RecordDelimiter></JSON>', '<JSON><RecordDelimiter></RecordDelimiter></JSON>', '<JSON><Foo>1</Foo></JSON>', '<Parquet/>', '<Foo/>',
    ]):
        add(f'out{i:02d}', outp=opt, key='basic.csv', expr='select a, b, c from s3object')
        add(f'outn{i:02d}', outp=opt, key='nested.json', inp='<JSON><Type>DOCUMENT</Type></JSON>', expr='select * from s3object s')
    # scan range
    for i, sc in enumerate(['<Start>0</Start><End>10</End>', '<Start>5</Start>', '<End>5</End>', '<Start>10</Start><End>5</End>', '<Start>99999</Start>',
                            '<Start>0</Start><End>99999</End>', '<Start>-1</Start>', '<Start>x</Start>', '', '<Start>3</Start><End>3</End>', '<End>0</End>', '<Start>0</Start>']):
        add(f'scan{i:02d}', scan=sc, key='basic.csv')
        add(f'scanj{i:02d}', scan=sc, key='lines.json', inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>')
        add(f'scanjd{i:02d}', scan=sc, key='doc.json', inp='<JSON><Type>DOCUMENT</Type></JSON>', outp='<JSON/>')
        add(f'scangz{i:02d}', scan=sc, key='data.csv.gz', comp='GZIP')
    # large result / limits
    add('big_all', key='big.csv', expr='select * from s3object')
    add('big_where', key='big.csv', expr='select a from s3object where cast(a as int) % 997 = 0')
    add('big_json', key='big.json', inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>', expr='select s.id from s3object s where s.id > 2990')
    add('big_count_json', key='big.json', inp='<JSON><Type>LINES</Type></JSON>', outp='<JSON/>', expr='select count(*) from s3object')
    probe_extra.cases(add)
    probe_left.cases(add)
    # missing object / bucket
    add('nokey', key='nosuchkey.csv')
    add('nobucket', key='basic.csv', bucket='nosuchbucket-zz')
    add('badquery', key='basic.csv', query='select')
    add('noselecttype', key='basic.csv', query='select')
    add('selecttype1', key='basic.csv', query='select&select-type=1')


def run_case(ep, name, kw):
    kw = dict(kw)
    key = kw.pop('key')
    bucket = kw.pop('bucket', BUCKET)
    query = kw.pop('query', 'select&select-type=2')
    body = xml_req(**kw)
    try:
        st, h, d = call(ep, 'POST', f'/{bucket}/{key}', query, body, {'Content-Type': 'application/xml'})
    except Exception as e:
        return ('EXC', repr(e)[:100])
    return summarize(st, h, d)


def main():
    go, rs = sys.argv[1], sys.argv[2]
    flt = sys.argv[3] if len(sys.argv) > 3 else ''
    for ep in (go, rs):
        call(ep, 'PUT', f'/{BUCKET}')
        for k, v in OBJECTS.items():
            st, _, d = call(ep, 'PUT', f'/{BUCKET}/{k}', '', v, {'Content-Type': 'application/octet-stream'})
            assert st == 200, (ep, k, st, d[:200])
    build_cases()
    nd = 0
    seen = set()
    dump = []
    for name, kw in Q:
        if flt and flt not in name:
            continue
        if name in seen:
            continue
        seen.add(name)
        a = run_case(go, name, kw)
        b = run_case(rs, name, kw)
        if os.environ.get('DUMP'):
            k2 = dict(kw)
            k2.pop('bucket', None); k2.pop('query', None)
            key = k2.pop('key')
            if key in OBJECTS and len(OBJECTS[key]) < 200000 and not kw.get('bucket') and not kw.get('query'):
                dump.append({'name': name, 'key': key, 'req': base64.b64encode(xml_req(**k2)).decode(), 'go': a})
        if a != b:
            nd += 1
            print(f'DIFF {name}: {kw.get("expr", "")[:80] if kw.get("expr") else ""} key={kw.get("key")}')
            print('   go  :', str(a)[:400])
            print('   rust:', str(b)[:400])
    print(f'cases {len(seen)} diffs {nd}')
    if os.environ.get('DUMP'):
        objs = {c['key']: base64.b64encode(OBJECTS[c['key']]).decode() for c in dump}
        json.dump({'objects': objs, 'cases': dump}, open(os.environ['DUMP'], 'w'), separators=(',', ':'))


if __name__ == '__main__':
    main()
