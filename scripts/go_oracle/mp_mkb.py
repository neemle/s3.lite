"""Create buckets: mp_mkb.py <endpoint> <bucket> [bucket ...]"""
import sys

from mp_lib import client

c = client(sys.argv[1])
for b in sys.argv[2:]:
    c.create_bucket(Bucket=b)
    print("created", b)
