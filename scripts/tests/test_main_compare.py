"""The comparison of failing tests with the base branch (scripts/ci/main_compare.py). python -m unittest discover -s scripts/tests"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "ci"))
import main_compare as mc  # noqa: E402

BRANCH = """\
     Running unittests src/lib.rs (/cargo-target/debug/deps/s3lite_core-0123456789abcdef)
running 3 tests
test a::ok_one ... ok
test a::broken_both ... FAILED
test a::broken_new ... FAILED
     Running unittests src/lib.rs (/cargo-target/debug/deps/s3lite_store-fedcba9876543210)
test a::broken_both ... FAILED
test b::only_here ... FAILED
test c::skipped ... ignored
"""
MAIN = """\
     Running unittests src/lib.rs (/cargo-target/debug/deps/s3lite_core-aaaaaaaaaaaaaaaa)
test a::ok_one ... ok
test a::broken_both ... FAILED
test a::broken_new ... ok
     Running unittests src/lib.rs (/cargo-target/debug/deps/s3lite_store-bbbbbbbbbbbbbbbb)
test a::broken_both ... ok
"""


class MainCompareTest(unittest.TestCase):
    def test_failures_are_keyed_by_binary_and_test(self):
        self.assertEqual(mc.failed(BRANCH), [("s3lite_core", "a::broken_both"), ("s3lite_core", "a::broken_new"),
                                             ("s3lite_store", "a::broken_both"), ("s3lite_store", "b::only_here")])

    def test_same_failure_is_pre_existing_everything_else_is_new(self):
        rows, ok = mc.compare(BRANCH, MAIN)
        self.assertEqual({(b, t): v for b, t, v, _ in rows},
                         {("s3lite_core", "a::broken_both"): "pre-existing", ("s3lite_core", "a::broken_new"): "new",
                          ("s3lite_store", "a::broken_both"): "new", ("s3lite_store", "b::only_here"): "new"})
        self.assertFalse(ok)

    def test_ok_only_when_every_failure_is_on_main(self):
        rows, ok = mc.compare(BRANCH.split("test a::broken_new")[0], MAIN)
        self.assertEqual([r[2] for r in rows], ["pre-existing"])
        self.assertTrue(ok)

    def test_a_failed_run_without_failing_tests_is_not_ok(self):
        rows, ok = mc.compare("error: could not compile `s3lite-core`\n", MAIN)
        self.assertEqual(rows, [])
        self.assertFalse(ok)

    def test_a_missing_main_log_makes_every_failure_new(self):
        rows, ok = mc.compare(BRANCH, "")
        self.assertTrue(rows and not ok and all(r[2] == "new" for r in rows))


if __name__ == "__main__":
    unittest.main()
