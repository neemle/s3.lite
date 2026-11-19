"""Unit tests of scripts/clippy_ratchet.py:  python -m unittest discover -s scripts/tests"""
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import clippy_ratchet as C  # noqa: E402


def diag(code, file_name, line=1, col=1):
    span = {"is_primary": True, "file_name": file_name, "line_start": line, "column_start": col}
    return {"reason": "compiler-message", "message": {"code": {"code": code}, "spans": [span]}}


class ModuleOfTest(unittest.TestCase):
    def test_root_package_keys_keep_three_components(self):
        self.assertEqual(C.module_of("src/cmd/iam_store/part_01_x.rs"), "src/cmd/iam_store")
        self.assertEqual(C.module_of("src/cmd/acl_handlers.rs"), "src/cmd/acl_handlers.rs")
        self.assertEqual(C.module_of("src/lib.rs"), "src/lib.rs")
        self.assertEqual(C.module_of("tests/golden_xml.rs"), "tests/golden_xml.rs")

    def test_crate_files_get_two_components_below_src(self):
        self.assertEqual(C.module_of("crates/s3lite-logger/src/internal/logger/audit/part_01.rs"), "crates/s3lite-logger/src/internal/logger")
        self.assertEqual(C.module_of("crates/s3lite-s3client/src/client.rs"), "crates/s3lite-s3client/src/client.rs")
        self.assertEqual(C.module_of("crates/s3lite-kernel/tests/it/net.rs"), "crates/s3lite-kernel/tests/it/net.rs")

    def test_windows_separators(self):
        self.assertEqual(C.module_of("crates" + chr(92) + "s3lite-x" + chr(92) + "src" + chr(92) + "a" + chr(92) + "b" + chr(92) + "c.rs"), "crates/s3lite-x/src/a/b")

    def test_crate_of(self):
        self.assertEqual(C.crate_of("crates/s3lite-logger/src/internal/logger|clippy::too_many_lines"), "crates/s3lite-logger")
        self.assertEqual(C.crate_of("src/cmd/iam|clippy::too_many_lines"), "s3lite")


class CountTest(unittest.TestCase):
    def write(self, msgs):
        fd, path = tempfile.mkstemp(suffix=".json")
        with os.fdopen(fd, "w") as f:
            for m in msgs:
                f.write(json.dumps(m) + chr(10))
            f.write("not json" + chr(10))
            f.write(json.dumps({"reason": "compiler-artifact"}) + chr(10))
        self.addCleanup(os.remove, path)
        return path

    def test_counts_per_module_and_lint(self):
        path = self.write([diag("clippy::too_many_lines", "src/cmd/iam/a.rs", 1), diag("clippy::too_many_lines", "src/cmd/iam/b.rs", 2),
                           diag("clippy::excessive_nesting", "crates/s3lite-x/src/a/b/c.rs"), diag("clippy::needless_return", "src/cmd/iam/a.rs")])
        self.assertEqual(dict(C.count(path)), {"src/cmd/iam|clippy::too_many_lines": 2, "crates/s3lite-x/src/a/b|clippy::excessive_nesting": 1})

    def test_the_naming_lints_are_counted_like_the_limit_lints(self):
        path = self.write([diag("clippy::min_ident_chars", "crates/s3lite-x/src/a/b/c.rs", 1, 5), diag("clippy::min_ident_chars", "crates/s3lite-x/src/a/b/c.rs", 2, 5),
                           diag("clippy::many_single_char_names", "src/cmd/iam/a.rs")])
        self.assertEqual(dict(C.count(path)), {"crates/s3lite-x/src/a/b|clippy::min_ident_chars": 2, "src/cmd/iam|clippy::many_single_char_names": 1})

    def test_generated_files_are_counted_and_duplicates_are_skipped(self):
        d = diag("clippy::too_many_lines", "src/cmd/x/a.rs", 7, 3)
        path = self.write([d, d, diag("clippy::too_many_lines", "src/cmd/x_gen.rs")])
        self.assertEqual(dict(C.count(path)), {"src/cmd/x|clippy::too_many_lines": 1, "src/cmd/x_gen.rs|clippy::too_many_lines": 1})

    def test_integration_tests_are_counted_and_src_test_modules_and_build_output_are_not(self):
        path = self.write([diag("clippy::too_many_lines", "tests/golden_xml.rs"), diag("clippy::too_many_lines", "crates/s3lite-x/tests/it/a.rs"),
                           diag("clippy::too_many_lines", "crates/s3lite-x/src/a/b.rs"), diag("clippy::min_ident_chars", "crates/s3lite-x/src/a/tests/c.rs"),
                           diag("clippy::min_ident_chars", "/cargo-target/debug/build/x/out/gen.rs")])
        stats = {}
        self.assertEqual(dict(C.count(path, stats)), {"tests/golden_xml.rs|clippy::too_many_lines": 1, "crates/s3lite-x/tests/it/a.rs|clippy::too_many_lines": 1,
                                                       "crates/s3lite-x/src/a/b.rs|clippy::too_many_lines": 1})
        self.assertEqual(stats["excluded"], 2)

    def test_by_crate_totals(self):
        counts = {"crates/s3lite-a/src/x/y|l": 3, "crates/s3lite-a/src/z.rs|l": 1, "src/cmd/q|l": 5}
        self.assertEqual(dict(C.by_crate(counts)), {"crates/s3lite-a": 4, "s3lite": 5})


if __name__ == "__main__":
    unittest.main()
