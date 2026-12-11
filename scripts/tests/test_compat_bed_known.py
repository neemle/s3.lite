"""The differences the compatibility bed accepts (scripts/compat_bed/known.py): only the listed ones, only for the reader and
the look they are listed for. python -m unittest discover -s scripts/tests"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "compat_bed"))
import known  # noqa: E402


class KnownDifferencesTest(unittest.TestCase):
    def test_a_listed_difference_is_accepted_for_its_reader_and_its_look(self):
        doomed = [("/admin/user/doomed-b", "not found", "disabled"), ("/admin/users/SVCDOOMEDA001", None, "<absent>")]
        self.assertEqual(known.unexpected("original", "4-handback", doomed), [])
        self.assertEqual(known.unexpected("original", "5-again", doomed), [])
        cors = [("/buckets/cfg/settings/cors/CORSRules", [1], "<absent>"), ("/buckets/cfg/settings/cors/error", "<absent>", "404")]
        self.assertEqual(known.unexpected("original", "2-takeover", cors), [])

    def test_the_same_difference_elsewhere_fails_the_bed(self):
        doomed = [("/admin/user/doomed-b", "not found", "disabled")]
        self.assertEqual(known.unexpected("ours", "4-handback", doomed), doomed, "this server reading is not the known case")
        self.assertEqual(known.unexpected("original", "3-continue", doomed), doomed, "another look")
        self.assertEqual(known.unexpected("original", "1-control", doomed), doomed, "the control run is noise-free")

    def test_a_path_that_only_starts_like_a_listed_one_fails(self):
        for path in ["/admin/user/doomed-b/extra", "/admin/user/doomed-c", "/buckets/other/settings/cors/CORSRules", "/buckets/plain/versions/k/body"]:
            self.assertEqual(len(known.unexpected("original", "4-handback", [(path, 1, 2)])), 1, path)
            self.assertEqual(len(known.unexpected("original", "2-takeover", [(path, 1, 2)])), 1 if "cors" not in path or "other" in path else 0, path)

    def test_every_entry_says_why(self):
        for entry in known.KNOWN:
            self.assertTrue(entry["why"] and entry["labels"] and entry["path"] and entry["reader"])


if __name__ == "__main__":
    unittest.main()
