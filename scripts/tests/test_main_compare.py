"""The comparison of failing tests with the base commit (scripts/ci/main_compare.py). python -m unittest discover -s scripts/tests"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "ci"))
import main_compare as mc  # noqa: E402


def panic(test, message, thread=11, line=7):
    return ("---- %s stdout ----\n\nthread '%s' (%d) panicked at src/a.rs:%d:5:\n%s\n"
            "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\n" % (test, test, thread, line, message))


def binary(name, tests, messages=None, summary=True, thread=11):
    """the log of one test binary: tests is [(name, 'ok'|'FAILED'|'ignored')]"""
    out = "     Running unittests src/lib.rs (/cargo-target/debug/deps/%s-0123456789abcdef)\n\nrunning %d tests\n" % (name, len(tests))
    out += "".join("test %s ... %s\n" % t for t in tests)
    bad = [t for t, state in tests if state == "FAILED"]
    if not summary:
        return out
    if bad:
        out += "\nfailures:\n\n" + "".join(panic(t, (messages or {}).get(t, "boom " + t), thread) for t in bad)
        out += "\nfailures:\n" + "".join("    %s\n" % t for t in bad) + "\n"
    out += "test result: %s. %d passed; %d failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.0%ds\n\n" % (
        "FAILED" if bad else "ok", len(tests) - len(bad), len(bad), thread % 10)
    if bad:
        out += "error: test failed, to rerun pass `-p %s --lib`\n" % name
    return out


CORE = binary("s3lite_core", [("a::ok_one", "ok"), ("a::broken", "FAILED")])
KEY = ("s3lite_core", "a::broken")


def verdicts(rows):
    return {(b, t): v for b, t, v, _ in rows}


class MainCompareTest(unittest.TestCase):
    def test_the_same_failure_on_main_is_pre_existing(self):
        rows, problems, ok = mc.compare(CORE + "error: 1 target failed:\n    `-p s3lite_core --lib`\n",
                                        binary("s3lite_core", [("a::ok_one", "ok"), ("a::broken", "FAILED")], thread=4242))
        self.assertEqual((verdicts(rows), problems, ok), ({KEY: "pre-existing"}, [], True))

    def test_failures_are_keyed_by_binary_and_test(self):
        log = CORE + binary("s3lite_store", [("a::broken", "FAILED")])
        self.assertEqual(mc.failed(log), [KEY, ("s3lite_store", "a::broken")])
        rows, _, ok = mc.compare(log, CORE + binary("s3lite_store", [("a::broken", "ok")]))
        self.assertEqual(verdicts(rows), {KEY: "pre-existing", ("s3lite_store", "a::broken"): "new"})
        self.assertFalse(ok)

    def test_passing_or_missing_on_main_is_new(self):
        for main in ["", binary("s3lite_core", [("a::broken", "ok")]), binary("s3lite_core", [("a::other", "ok")])]:
            rows, _, ok = mc.compare(CORE, main)
            self.assertEqual((verdicts(rows), ok), ({KEY: "new"}, False), main)

    def test_another_assertion_in_the_same_test_is_new(self):
        for message in ["assertion `left == right` failed\n  left: 1\n right: 2", "boom a::broken and more"]:
            branch = binary("s3lite_core", [("a::broken", "FAILED")], {"a::broken": message})
            rows, problems, ok = mc.compare(branch, CORE)
            self.assertEqual((verdicts(rows), problems, ok), ({KEY: "new"}, [], False), message)
            self.assertEqual(rows[0][3], "FAILED, not with the same output")

    def test_the_same_message_at_another_line_is_new(self):
        moved = CORE.replace("src/a.rs:7:5", "src/a.rs:90:5")
        self.assertFalse(mc.compare(moved, CORE)[2])

    def test_a_failure_without_output_is_not_called_the_same(self):
        bare = "     Running unittests src/lib.rs (/t/s3lite_core-0123456789abcdef)\ntest a::broken ... FAILED\n" \
               "test result: FAILED. 0 passed; 1 failed; 0 ignored\n"
        self.assertEqual(verdicts(mc.compare(bare, bare)[0]), {KEY: "new"})

    def test_an_abort_elsewhere_is_not_masked_by_a_known_failure(self):
        aborted = binary("s3lite_store", [("b::one", "ok")], summary=False)
        cargo = ("error: test failed, to rerun pass `-p s3lite-store --lib`\n\nCaused by:\n  process didn't exit successfully: "
                 "`/cargo-target/debug/deps/s3lite_store-fedcba9876543210` (signal: 6, SIGABRT: process abort signal)\n")
        for branch in [CORE + aborted, CORE + aborted + cargo, aborted + CORE, CORE + aborted + CORE.replace("s3lite_core", "x")]:
            rows, problems, ok = mc.compare(branch, CORE)
            self.assertEqual(verdicts(rows)[KEY], "pre-existing")
            self.assertTrue(problems and not ok, branch)

    def test_a_crash_after_the_result_line_is_not_masked(self):
        crashed = binary("s3lite_store", [("b::one", "ok")]) + \
            "Caused by:\n  process didn't exit successfully: `/t/s3lite_store` (signal: 11, SIGSEGV: invalid memory reference)\n"
        _, problems, ok = mc.compare(CORE + crashed, CORE)
        self.assertTrue(problems and not ok)

    def test_a_build_error_next_to_a_known_failure_is_not_ok(self):
        _, problems, ok = mc.compare(CORE + "error: could not compile `s3lite-store` (lib test) due to 1 previous error\n", CORE)
        self.assertTrue(problems and not ok)

    def test_more_failed_targets_than_failures_show_is_not_ok(self):
        _, problems, ok = mc.compare(CORE + "error: 2 targets failed:\n    `-p s3lite-core --lib`\n    `-p s3lite-store --lib`\n", CORE)
        self.assertTrue(problems and not ok)

    def test_a_count_of_failures_that_are_not_named_is_not_ok(self):
        short = CORE.replace("1 passed; 1 failed", "0 passed; 2 failed")
        _, problems, ok = mc.compare(short, CORE)
        self.assertTrue(problems and not ok)

    def test_a_should_panic_failure_is_seen(self):
        log = binary("s3lite_core", [("a::broken", "FAILED")]).replace("test a::broken ...", "test a::broken - should panic ...")
        self.assertEqual(mc.failed(log), [KEY])

    def test_a_failed_run_without_failing_tests_is_not_ok(self):
        rows, problems, ok = mc.compare("error: could not compile `s3lite-core`\n", CORE)
        self.assertEqual((rows, ok), ([], False))
        self.assertTrue(problems)


if __name__ == "__main__":
    unittest.main()
