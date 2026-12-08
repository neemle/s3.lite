"""Drops the cases whose answer is not a function of the request in Go itself, from the fixture the probe dumped:
 * tiny / scalar JSON DOCUMENT inputs and the document reader over a failing decompressor of 16 bytes or less: the decoder races
   its fill goroutine there (jstream scanner.remaining() is the maximum integer until the fill goroutine's second read has seen
   the end of the input, and whether that happened before the decoder asks differs from run to run),
 * `limit 0` over JSON lines (BytesScanned depends on how far the read ahead got),
 * the zstd objects whose damage is inside the entropy coded part of a block (zstd_text_gaps.txt, next to the codec fixture):
   klauspost words those errors, libzstd does not.
A JSON DOCUMENT request over an object that decompresses to 5 bytes or less (answers.tsv of the codec fixture, written from the
same dump just before) is the same race, and the answers of the codec fixture are cut down to the objects that are kept.
usage: filter.py <cases.json>   (rewrites the file and the answers of the codec fixture)"""
import base64
import json
import os
import sys

p = sys.argv[1]
here = os.path.dirname(os.path.abspath(__file__))
d = json.load(open(p))
codecs = os.path.join(here, '..', '..', 'reference_s3select_codecs')
gaps = set(open(os.path.join(codecs, 'zstd_text_gaps.txt')).read().split())
answers = open(os.path.join(codecs, 'answers.tsv'), encoding='utf-8').read().splitlines()
tiny = {a.split(chr(9))[0] for a in answers if int(a.split(chr(9))[2]) <= 5}


def racy(c):
    n, size = c['name'], len(base64.b64decode(d['objects'][c['key']]))
    if n.startswith(('tiny_DOCUMENT', 'tinyc_DOCUMENT')) or n in ('sqlj044', 'sqlj061', 'scanjd09'):
        return True
    if n.startswith('zlj_') and c['key'] in tiny:
        return True
    return ('DOCUMENT' in n or 'document' in n) and size <= 16


d['cases'] = [c for c in d['cases'] if not racy(c) and c['key'] not in gaps]
keys = {c['key'] for c in d['cases']}
# the objects of the zstd gaps stay: the codec fixture (tests/s3select_codecs_go.rs) reads them
d['objects'] = {k: v for k, v in d['objects'].items() if k in keys or k in gaps}
json.dump(d, open(p, 'w'), separators=(',', ':'))
with open(os.path.join(codecs, 'answers.tsv'), 'w', encoding='utf-8', newline='') as f:
    f.writelines(a + chr(10) for a in answers if a.split(chr(9))[0] in d['objects'])
print(len(d['cases']), 'cases')
