"""Overwrite existing objects of bucket 'many' (unversioned, spread over the pools): mp_over.py <endpoint> <count> [seed]
Used with a drive taken away: the writes still reach quorum, the missed drive becomes an MRF (partial operation) entry."""
import concurrent.futures as cf
import sys

from common import pattern
from mp_lib import client

ep, n = sys.argv[1], int(sys.argv[2])
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 7000
c = client(ep)


def put(i):
    key = ("p%d/" % (i % 10) if i % 4 else "") + "k%05d" % i
    c.put_object(Bucket="many", Key=key, Body=pattern(i % 700 + 1, seed + i))


with cf.ThreadPoolExecutor(12) as ex:
    for f in [ex.submit(put, i) for i in range(n)]:
        f.result()
print("overwrote %d objects of bucket many (seed %d)" % (n, seed))
