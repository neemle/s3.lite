"""Cut small regression fixtures out of a suite result: mp_extract.py <kind> <data-root-or-file> <out> [n]
  pool|rebalance   <data-root> <out>   the raw pool.bin / rebalance.bin object (4 byte header + msgp body) of pool dir p1
  mrf              <list.bin> <out> n  header + the first n partial operations
Used to build tests/fixtures/go_pools (fixtures written by the Go reference and by the Rust port)."""
import os
import sys

import msgpack
from mp_xl import read_config_object

kind, src, out = sys.argv[1:4]
if kind in ("pool", "rebalance"):
    name = {"pool": "pool.bin", "rebalance": "rebalance.bin"}[kind]
    pdir = os.path.join(src, "p1")
    paths = [os.path.join(pdir, d, ".minio.sys", name, "xl.meta") for d in sorted(os.listdir(pdir))]
    open(out, "wb").write(read_config_object(paths))
else:
    n = int(sys.argv[4])
    b = open(src, "rb").read()
    up = msgpack.Unpacker(raw=False, strict_map_key=False)
    up.feed(b[4:])
    for _ in range(n):
        up.unpack()
    open(out, "wb").write(b[:4 + up.tell()])
print("wrote", out, os.path.getsize(out))
