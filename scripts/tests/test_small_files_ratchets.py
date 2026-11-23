"""Unit tests of scripts/file_size_ratchet.py and scripts/glob_import_ratchet.py:
python -m unittest discover -s scripts/tests"""
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
import file_size_ratchet as F  # noqa: E402
import glob_import_ratchet as G  # noqa: E402


class FileSizeTest(unittest.TestCase):
    def test_a_file_over_the_limit_that_is_not_in_the_baseline_fails(self):
        bad, off = F.evaluate({"crates/a/src/x.rs": 301, "crates/a/src/y.rs": 300}, {"offenders": {}}, 300)
        self.assertEqual(list(off), ["crates/a/src/x.rs"])
        self.assertEqual(len(bad), 1)

    def test_a_baseline_file_may_shrink_but_not_grow(self):
        base = {"offenders": {"crates/a/src/x.rs": 400}}
        self.assertEqual(F.evaluate({"crates/a/src/x.rs": 399}, base, 300)[0], [])
        self.assertEqual(len(F.evaluate({"crates/a/src/x.rs": 401}, base, 300)[0]), 1)

    def test_exempt_files_are_capped_at_their_recorded_size(self):
        base = {"offenders": {}, "exempt": {"crates/k/src/mimedb.rs": {"lines": 1209, "reason": "data table"}}}
        self.assertEqual(F.evaluate({"crates/k/src/mimedb.rs": 1209}, base, 300)[0], [])
        self.assertEqual(len(F.evaluate({"crates/k/src/mimedb.rs": 1210}, base, 300)[0]), 1)

    def test_line_count_counts_a_last_line_without_newline(self):
        with tempfile.NamedTemporaryFile("w", suffix=".rs", delete=False, newline="") as fh:
            fh.write("a\nb")
        try:
            self.assertEqual(F.line_count(fh.name), 2)
        finally:
            os.unlink(fh.name)


class GlobImportTest(unittest.TestCase):
    def test_private_and_reexport_globs_are_counted(self):
        text = "use crate::prelude::*;\npub use inner::*;\nuse std::io::{self, Read};\n"
        self.assertEqual(G.count_text(text, "crates/a/src/x.rs"), {"private": 1, "reexport": 1})

    def test_super_glob_is_allowed_in_test_modules_only(self):
        text = "use super::*;\n"
        self.assertEqual(G.count_text(text, "crates/a/src/x.rs")["private"], 1)
        self.assertEqual(G.count_text(text, "crates/a/src/x/tests.rs")["private"], 0)
        inline = "fn f() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n}\n"
        self.assertEqual(G.count_text(inline, "crates/a/src/x.rs")["private"], 0)

    def test_nested_glob_in_a_group_counts(self):
        self.assertEqual(G.count_text("use a::{b, c::*};\n", "crates/a/src/x.rs")["private"], 1)


if __name__ == "__main__":
    unittest.main()
