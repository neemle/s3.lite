"""Decode raw msgp state files into JSON: mp_unpack.py <kind> <in> <out.json>
  kind=tracker   .healing.bin (one msgp map, no header)
  kind=mrf       .heal/mrf/list.bin (4 byte header format/version, then a stream of PartialOperation maps)
Times become 'T:<sec>.<nsec>', byte strings become hex."""
import json
import struct
import sys

import msgpack

kind, src, dst = sys.argv[1:4]


def ext(code, data):
    if code == 5 and len(data) == 12:
        s, ns = struct.unpack(">qi", data)
        return "T:%d.%09d" % (s, ns)
    return {"ext": code, "hex": data.hex()}


b = open(src, "rb").read()
if kind == "tracker":
    out = msgpack.unpackb(b, raw=False, ext_hook=ext, strict_map_key=False)
else:
    hdr = {"format": struct.unpack("<H", b[0:2])[0], "version": struct.unpack("<H", b[2:4])[0]}
    up = msgpack.Unpacker(raw=False, ext_hook=ext, strict_map_key=False)
    up.feed(b[4:])
    out = {"header": hdr, "ops": list(up)}
json.dump(out, open(dst, "w"), indent=1, sort_keys=True, default=lambda o: o.hex() if isinstance(o, bytes) else str(o))
print(kind, "decoded", dst)
