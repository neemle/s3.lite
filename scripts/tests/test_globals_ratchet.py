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


class RepoRatchetTest(unittest.TestCase):
    def test_repo_is_within_the_baseline(self):
        self.assertEqual(G.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()
