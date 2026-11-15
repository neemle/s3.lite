"""Damaged copies of the compressed objects of the end to end fixture: a few bytes changed, the stream cut, or a few bytes
inserted, at random places (fixed seed). usage: mkfuzz.py <cases.json> <fuzz.json>"""
import base64
import json
import random
import sys

BASES = ['g_dyn.csv.gz', 'g_fls.csv.gz', 'g_sto.csv.gz', 'g_fix.csv.gz', 'b_s.csv.bz2', 'b_m.csv.bz2', 'lsize', 'lbck', 'ltwo',
         'lsmall', 'lnoise', 'zsmall', 'ztwo', 'zncrc', 'zbig']
PER_BASE = 20

objs = json.load(open(sys.argv[1]))['objects']
r = random.Random(83)
out = {}
for b in BASES:
    if b not in objs:
        continue
    raw = base64.b64decode(objs[b])
    pre, _, ext = b.partition('.')
    for i in range(PER_BASE):
        x = bytearray(raw)
        m = r.random()
        if m < 0.5:
            for _ in range(r.choice([1, 1, 2, 3])):
                x[r.randrange(len(x))] ^= r.randrange(1, 256)
        elif m < 0.75:
            x = x[:r.randrange(1, len(x))]
        else:
            p = r.randrange(len(x))
            x = x[:p] + bytes([r.randrange(256)]) * r.randrange(1, 5) + x[p:]
        out[f'{pre}.rf{i}' + ('.' + ext if ext else '')] = base64.b64encode(bytes(x)).decode()
json.dump({'objects': out}, open(sys.argv[2], 'w'), separators=(',', ':'))
print(len(out), 'damaged objects')
