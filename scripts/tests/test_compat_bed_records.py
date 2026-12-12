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
import tier  # noqa: E402


def pack(x):
    """the few MessagePack forms an xl.meta of the test needs"""
    if isinstance(x, int):
        return b"\xce" + struct.pack(">I", x)
    if isinstance(x, str):
        return b"\xd9" + bytes([len(x)]) + x.encode()
    if isinstance(x, bytes):
        return b"\xc4" + bytes([len(x)]) + x
    return b"\xde" + struct.pack(">H", len(x)) + b"".join(pack(k) + pack(v) for k, v in x.items())


def xl_meta(index, shard, size, data_shards=2):
    obj = {"EcM": data_shards, "EcIndex": index, "Size": size, "MetaSys": {"x-minio-internal-inline-data": b"true"}}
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

    def test_the_outline_tells_apart_peers_stored_under_the_ids_of_each_other(self):
        def state(peers):
            data = {"srState": {"peers": {key: {"deploymentID": i, "name": name} for key, i, name in peers}}}
            record = {"data": json.dumps(data, separators=(",", ":")).encode(), "meta keys": []}
            return records.document(record, {"1": "<A>", "2": "<B>"})

        right = state([("1", "1", "siteA"), ("2", "2", "siteB")])
        self.assertNotEqual(right, state([("1", "2", "siteA"), ("2", "1", "siteB")]))
        self.assertNotEqual(right, state([("1", "1", "siteB"), ("2", "2", "siteA")]))
        self.assertNotEqual(right, state([("siteA", "1", "siteA"), ("siteB", "2", "siteB")]))

    def test_a_record_missing_for_a_writer_is_a_failure(self):
        both = {"original": {"turn": {"size": 1}}, "ours": {"turn": {"size": 1}}}
        self.assertEqual(records.compare_writers("single", ["turn"], both), 0)
        for written in ({"original": both["original"]}, {}, {"original": {"turn": None}, "ours": {"turn": None}},
                        {"original": both["original"], "ours": {"turn": {"size": 2}}}):
            self.assertEqual(records.compare_writers("single", ["turn"], written), 1)
        self.assertEqual(tier.compare_writers("single", {"ours": {turn: {"size": 1} for turn in tier.TURNS}}), 1)

    def test_a_tier_record_has_to_hold_the_account_that_was_set_last(self):
        with tempfile.TemporaryDirectory() as root:
            directory = os.path.join(root, records.disk.SYS, records.TIER_CONFIG)
            os.makedirs(directory)
            content = " ".join(tier.ACCOUNTS["a"]).encode()
            obj = xl_meta(1, content, len(content), data_shards=1)
            with open(os.path.join(directory, "xl.meta"), "wb") as f:
                f.write(obj)
            self.assertEqual(tier.stored([root], tier.ACCOUNTS["a"], None)[1], [])
            self.assertEqual(len(tier.stored([root], tier.ACCOUNTS["b"], None)[1]), 2)
            self.assertIsNone(tier.stored([os.path.join(root, "empty")], tier.ACCOUNTS["a"], None)[0])


if __name__ == "__main__":
    unittest.main()
