"""The record reading of the compatibility bed (scripts/compat_bed/records.py): what two writers must have in common.
python -m unittest discover -s scripts/tests"""
import json
import os
import struct
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "compat_bed"))
import records  # noqa: E402


def pack(x):
    """the few MessagePack forms an xl.meta of the test needs"""
    if isinstance(x, int):
        return b"\xce" + struct.pack(">I", x)
    if isinstance(x, str):
        return b"\xd9" + bytes([len(x)]) + x.encode()
    if isinstance(x, bytes):
        return b"\xc4" + bytes([len(x)]) + x
    return b"\xde" + struct.pack(">H", len(x)) + b"".join(pack(k) + pack(v) for k, v in x.items())


def xl_meta(index, shard, size):
    obj = {"EcM": 2, "EcIndex": index, "Size": size, "MetaSys": {"x-minio-internal-inline-data": b"true"}}
    block = pack(3) + pack(3) + pack(1) + pack(b"header") + pack(pack({"V2Obj": obj}))
    inline = pack({"null": b"h" * records.HASH_BYTES + shard})
    return b"XL2 " + struct.pack("<HH", 1, 3) + pack(block) + pack(0) + b"\x01" + inline


class RecordsTest(unittest.TestCase):
    def test_a_record_is_put_together_from_the_data_shards(self):
        with tempfile.TemporaryDirectory() as root:
            drives = []
            for i, (index, shard) in enumerate([(3, b"parity"), (2, b"def\0"), (1, b"abc")]):
                drives.append(os.path.join(root, "d%d" % i))
                directory = os.path.join(drives[-1], records.disk.SYS, "config", "r")
                os.makedirs(directory)
                with open(os.path.join(directory, "xl.meta"), "wb") as f:
                    f.write(xl_meta(index, shard, 6))
            record = records.read(drives, "config/r")
            self.assertEqual(record["data"], b"abcdef")
            self.assertEqual(records.comparable(record)["hex"], b"abcdef".hex())
            self.assertIsNone(records.read(drives, "config/absent"))

    def test_the_outline_keeps_the_order_of_names_and_the_order_of_peer_ids(self):
        def state(peers, when):
            data = {"srState": {"peers": {i: {"deploymentID": i, "name": i.upper()} for i in peers}, "updatedAt": when}}
            return records.document({"data": json.dumps(data, separators=(",", ":")).encode(), "meta keys": []})

        first = state(["a", "b"], "2026-01-02T03:04:05.5Z")
        self.assertEqual(first, state(["a", "b"], "2027-09-08T07:06:05Z"))
        self.assertNotEqual(first, state(["b", "a"], "2026-01-02T03:04:05.5Z"))
        self.assertNotEqual(first, state(["a", "b"], records.ZERO_TIME))
        self.assertTrue(first["compact"])


if __name__ == "__main__":
    unittest.main()
