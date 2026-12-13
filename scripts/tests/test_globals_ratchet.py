"""Unit tests of scripts/appstate (rsscan, globals_census) and the repo-wide globals ratchet:
python -m unittest discover -s scripts/tests"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "appstate"))
import globals_census as G  # noqa: E402
import rsscan as R  # noqa: E402


class BlankTest(unittest.TestCase):
    def test_comments_and_literals_are_blanked(self):
        src = 'let a = "static X: u8 = 1;"; // static Y: u8 = 2;\n/* static Z: u8 = 3; */ let c = \'x\'; let r = r#"a"b"#;\n'
        out = R.blank(src)
        self.assertEqual(len(out), len(src))
        self.assertNotIn("static", out)
        self.assertEqual(out.count("\n"), 2)

    def test_lifetimes_survive(self):
        self.assertIn("'a", R.blank("fn f<'a>(x: &'a str) {}"))


class StaticsTest(unittest.TestCase):
    def test_multiline_item_with_closure_and_generics(self):
        src = ("pub static globalA: Lazy<PLRwLock<Vec<(u8, u8)>>> = Lazy::new(|| {\n    PLRwLock::new(Vec::new())\n});\n"
               "static B: AtomicBool = AtomicBool::new(false);\n    static local: u8 = 1;\n")
        got = R.module_statics(src)
        self.assertEqual([s["name"] for s in got], ["globalA", "B"])
        self.assertTrue(got[0]["init"].startswith("Lazy::new(|| {"))
        self.assertEqual(got[1]["ty"], "AtomicBool")

    def test_fn_pointer_arrow_is_not_an_angle(self):
        got = R.module_statics("static H: Option<fn() -> u8> = None;\n")
        self.assertEqual(got[0]["ty"], "Option<fn() -> u8>")


class ClassifyTest(unittest.TestCase):
    def test_state_vs_constant(self):
        self.assertTrue(G.is_state("globalX", "Lazy<Foo>"))
        self.assertTrue(G.is_state("x", "AtomicBool"))
        self.assertFalse(G.is_state("RE", "Lazy<Regex>"))
        self.assertFalse(G.is_state("T", "LazyLock<MetricDescriptor>"))
        self.assertFalse(G.is_state("c", "Lazy<Vec<String>>"))


class CompareTest(unittest.TestCase):
    def blk(self, **by_file):
        return dict(total=sum(by_file.values()), by_crate={}, by_file=by_file)

    def doc(self, s, u, r):
        return dict(statics=self.blk(**s), global_uses=self.blk(**u), refs=self.blk(**r))

    def test_equal_and_lower_pass(self):
        b = self.doc({"a.rs": 2}, {"a.rs": 5}, {"a.rs": 7})
        self.assertEqual(G.compare(b, self.doc({"a.rs": 1}, {"a.rs": 5}, {"a.rs": 6})), [])

    def test_new_static_in_new_file_fails(self):
        b = self.doc({"a.rs": 1}, {}, {"a.rs": 1})
        msgs = G.compare(b, self.doc({"a.rs": 1, "b.rs": 1}, {}, {"a.rs": 1, "b.rs": 1}))
        self.assertTrue(any("b.rs" in m for m in msgs))

    def test_total_growth_fails(self):
        b = self.doc({}, {"a.rs": 1}, {"a.rs": 1})
        self.assertTrue(G.compare(b, self.doc({}, {"a.rs": 2}, {"a.rs": 2})))


class AllowListTest(unittest.TestCase):
    def st(self, file, name):
        return dict(file=file, name=name, ty="AtomicBool", kind="Atomic", span=(0, 1))

    def test_allowed_statics_are_split_off_and_stale_entries_found(self):
        statics = [self.st("a.rs", "X"), self.st("b.rs", "Y")]
        counted, allowed, stale = G.split_allowed(statics, {("a.rs", "X"): "why", ("c.rs", "Z"): "gone"})
        self.assertEqual([s["name"] for s in counted], ["Y"])
        self.assertEqual([s["name"] for s in allowed], ["X"])
        self.assertEqual(stale, [("c.rs", "Z")])

    def test_allowed_name_is_not_counted_as_a_use_in_its_own_file(self):
        src = {"crates/k/src/env.rs": "static globalRootCAs: RwLock<u8> = x; fn f() { globalRootCAs.read(); }"}
        allowed = [self.st("crates/k/src/env.rs", "globalRootCAs")]
        uses, acc, per = G.count_uses(src, [], allowed)
        self.assertEqual(sum(uses.values()), 0)

    def test_the_checked_in_allow_list_is_complete(self):
        allow = G.load_allow()
        self.assertTrue(allow and all(r.strip() for r in allow.values()), "every entry has a reason")
        _, statics = G.collect()
        self.assertEqual(G.split_allowed(statics)[2], [], "no stale entry")


class TestPathTest(unittest.TestCase):
    def test_a_unit_tests_folder_is_test_code(self):
        self.assertTrue(R.is_test_path("crates/k/src/flow_tests/flow_sites.rs"))
        self.assertTrue(R.is_test_path("crates\\k\\src\\flow_tests\\deeper\\sites.rs"))

    def test_a_production_path_that_only_mentions_tests_is_source(self):
        self.assertFalse(R.is_test_path("crates/k/src/speedtest/run.rs"))
        self.assertFalse(R.is_test_path("crates/k/src/flow_tests.d/run.rs"))
        self.assertFalse(R.is_test_path("crates/k/src/latests.rs"))


class RepoRatchetTest(unittest.TestCase):
    def test_repo_is_within_the_baseline(self):
        self.assertEqual(G.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()
