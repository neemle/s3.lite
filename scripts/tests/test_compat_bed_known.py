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
        doomed = [("/admin/user/doomed-b", "not found", "disabled"), ("/admin/users/SVCDOOMEDA001", "<absent>", None)]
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

    def test_the_values_must_be_the_expected_ones(self):
        cors = ("/buckets/cfg/settings/cors/error", "<absent>", "NoSuchCORSConfiguration/404")
        self.assertEqual(known.unexpected("original", "2-takeover", [cors]), [], "the 404 of the original is the known case")
        for after in ["500", "InternalError/500", "<absent>", None]:
            bad = [("/buckets/cfg/settings/cors/error", "<absent>", after)]
            self.assertEqual(known.unexpected("original", "2-takeover", bad), bad, "a server error is not the known case: %s" % after)
        rules = ("/buckets/cfg/settings/cors/CORSRules", [{"AllowedMethods": ["GET"]}], "<absent>")
        self.assertEqual(known.unexpected("original", "2-takeover", [rules]), [])
        for bad in [("/buckets/cfg/settings/cors/CORSRules", "<absent>", "<absent>"), ("/buckets/cfg/settings/cors/CORSRules", [1], [2])]:
            self.assertEqual(known.unexpected("original", "2-takeover", [bad]), [bad])

    def test_a_tombstone_read_must_look_like_one(self):
        svc = "error: Unable to get information of the specified service account: Access Denied. (Authentication failed)"
        good = [("/admin/svc/SVCDOOMEDA001", "not found", svc), ("/admin/user/doomed-a", "not found", ["disabled", []]), ("/admin/users/doomed-a", "<absent>", None)]
        self.assertEqual(known.unexpected("original", "5-again", good), [])
        swapped = [(path, after, before) for path, before, after in good]
        self.assertEqual(known.unexpected("original", "5-again", swapped), [], "the looks come in the other order when the original wrote first")
        bad = [("/admin/svc/SVCDOOMEDA001", "not found", "error: internal error"), ("/admin/user/doomed-a", "not found", "internal error"),
               ("/admin/user/doomed-a", "enabled", ["disabled", []]), ("/admin/users/doomed-a", "<absent>", "x")]
        self.assertEqual(known.unexpected("original", "5-again", bad), bad)
        swapped_cors = [("/buckets/cfg/settings/cors/error", "NoSuchCORSConfiguration/404", "<absent>")]
        self.assertEqual(known.unexpected("original", "2-takeover", swapped_cors), swapped_cors, "the CORS look is not symmetric")

    def test_every_entry_says_why(self):
        for entry in known.KNOWN:
            self.assertTrue(entry["why"] and entry["labels"] and entry["path"] and entry["reader"])
            self.assertTrue(callable(entry["before"]) and callable(entry["after"]))


if __name__ == "__main__":
    unittest.main()
