"""The structural differences the compatibility bed accepts (scripts/compat_bed/structure.py) and the stable paths they are
found under (disk.py). python -m unittest discover -s scripts/tests"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "compat_bed"))
import disk  # noqa: E402
import structure  # noqa: E402

META = "x-minio-internal-"


def meta(*keys):
    return {"lock/default/xl.meta": {"versions": [{"MetaSys": [META + "inline-data", *keys], "MetaUsr": ["etag"]}]}}


class StructureDifferencesTest(unittest.TestCase):
    def test_lists_of_objects_are_compared_item_by_item(self):
        found = structure.diff(meta(), meta(META + "objectlock-retention-timestamp"))
        self.assertEqual([d[0] for d in found], ["/lock/default/xl.meta/versions[0]/MetaSys"])
        self.assertEqual(structure.unexplained(found), [])

    def test_another_key_in_the_same_place_fails(self):
        for extra in [[META + "other"], [META + "objectlock-retention-timestamp", META + "other"]]:
            found = structure.diff(meta(), meta(*extra))
            self.assertEqual(structure.unexplained(found), found, extra)

    def test_the_listed_keys_on_the_other_side_fail(self):
        found = structure.diff(meta(META + "objectlock-retention-timestamp"), meta())
        self.assertEqual(structure.unexplained(found), found)

    def test_a_file_only_one_server_writes_fails(self):
        found = structure.diff({".minio.sys/new/xl.meta": {"a": 1}}, {})
        self.assertEqual(len(structure.unexplained(found)), 1)

    def test_cors_keys_are_accepted_only_on_the_bucket_that_has_cors(self):
        for bucket, accepted in [("cfg", True), ("plain", False)]:
            path = "/.minio.sys/buckets/%s/.metadata.bin/xl.meta/record/msgpack/CorsConfigXML" % bucket
            self.assertEqual(structure.unexplained([(path, "<absent>", "bytes")]) == [], accepted, bucket)

    def test_a_reordered_rest_fails(self):
        fits = structure.only(ours=["c"])
        self.assertTrue(fits(["a", "b"], ["a", "c", "b"]))
        self.assertFalse(fits(["a", "b"], ["b", "a", "c"]))

    def test_shapes_get_their_suffix_in_an_order_of_their_own(self):
        one, two = {"a": 1}, {"b": 2}
        self.assertEqual(disk.collapse({"k": [two, one, two]}), disk.collapse({"k": [one, two]}))
        self.assertEqual(disk.collapse({"k": [two, one]}), {"k": one, "k+": two})

    def test_the_digest_of_a_pending_upload_stays_and_a_temporary_access_key_goes(self):
        digest = "ab" * 32
        upload = "01234567-89ab-cdef-0123-456789abcdefx17"
        self.assertEqual(disk.structure_key(".minio.sys/multipart/%s/%s/xl.meta" % (digest, upload)),
                         ".minio.sys/multipart/%s/<uuid>/xl.meta" % digest)
        self.assertEqual(disk.structure_key(".minio.sys/config/iam/sts/CB4L1JQ3MEGK7OVX2ZSJ/identity.json/xl.meta"),
                         ".minio.sys/config/iam/sts/<key>/identity.json/xl.meta")


if __name__ == "__main__":
    unittest.main()
