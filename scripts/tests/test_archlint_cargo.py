"""Unit tests of the `--cargo` mode of scripts/archlint.py:  python -m unittest discover -s scripts/tests"""
import contextlib
import io
import json
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
import archlint as A  # noqa: E402

CFG = {
    "cargo": {
        "no_lateral": ["R3"],
        "dev_only": ["kit"],
        "ranks": {"R0": ["low", "low2"], "R1": ["mid"], "R3": ["app1", "app2"], "R4": ["root"]},
    }
}


def meta(**deps):
    """meta(a=[("b", None)]) -> metadata where crate a depends on b ("dev"/"build"/None = normal)."""
    pkgs = []
    for name, ds in deps.items():
        pkgs.append({"name": name, "dependencies": [{"name": d, "kind": k} for d, k in ds]})
    return {"packages": pkgs}


def judge(**deps):
    members, edges = A.cargo_edges(meta(**deps))
    return A.cargo_judge(A.cargo_rules(CFG), members, edges)


class RulesTest(unittest.TestCase):
    def test_positions(self):
        r = A.cargo_rules(CFG)
        self.assertEqual(r.pos["low2"], (0, 1))
        self.assertEqual(r.pos["root"], (4, 0))
        self.assertEqual(r.no_lateral, {3})
        self.assertEqual(r.dev_only, {"kit"})

    def test_rejects_bad_rank_key(self):
        with self.assertRaises(ValueError):
            A.cargo_rules({"cargo": {"ranks": {"X1": ["a"]}}})

    def test_rejects_bad_lateral_key(self):
        with self.assertRaises(ValueError):
            A.cargo_rules({"cargo": {"ranks": {"R0": ["a"]}, "no_lateral": ["seven"]}})

    def test_rejects_duplicate_crate(self):
        with self.assertRaises(ValueError):
            A.cargo_rules({"cargo": {"ranks": {"R0": ["a"], "R1": ["a"]}}})

    def test_rejects_missing_table(self):
        with self.assertRaises(ValueError):
            A.cargo_rules({})

    def test_real_modules_toml_is_valid(self):
        cfg = A.load_toml(os.path.join(HERE, "..", "..", "arch", "modules.toml"))
        rules = A.cargo_rules(cfg)
        self.assertEqual(rules.pos["s3lite"][0], 9)
        self.assertLess(rules.pos["s3lite-gostd"][0], rules.pos["s3lite-kernel"][0])
        self.assertIn("s3lite-testkit", rules.dev_only)


class OwnsTest(unittest.TestCase):
    """`cargo = ".."` on a [crates.*] entry and the [cargo.owns] table are validated by the module model."""

    def model(self, crate_extra="", owns=""):
        lines = [
            "[meta]", "exact = []",
            "[zones.z]", "rank = 0", 'may_depend_on = ["z"]', "same_crate_only = []", "waived = false",
            "[crates.c1]", 'zone = "z"', crate_extra, 'modules = ["a::b", "a::c"]',
            "[cargo]", "[cargo.ranks]", 'R0 = ["real1", "real2"]', owns,
        ]
        return A.Model(A._mini_toml(chr(10).join(lines)))

    def test_valid_declarations(self):
        self.assertEqual(self.model('cargo = "real1"', "[cargo.owns]" + chr(10) + 'real2 = ["a::b"]').errors, [])

    def test_unknown_cargo_crate_is_an_error(self):
        errs = self.model('cargo = "nope"').errors
        self.assertEqual(len(errs), 1)
        self.assertIn("not a ranked workspace crate", errs[0])

    def test_owns_must_name_ranked_crates_and_declared_modules(self):
        owns = chr(10).join(["[cargo.owns]", 'ghost = ["a::b"]', 'real1 = ["a::zzz"]'])
        errs = self.model("", owns).errors
        self.assertEqual(len(errs), 2)
        self.assertTrue(any("cargo.owns.ghost" in e for e in errs))
        self.assertTrue(any("undeclared module a::zzz" in e for e in errs))

    def test_real_modules_toml_declarations_are_consistent(self):
        cfg = A.load_toml(os.path.join(HERE, "..", "..", "arch", "modules.toml"))
        self.assertEqual(A.Model(cfg).errors, [])
        self.assertIn("domain::kernel", cfg["cargo"]["owns"]["s3lite-kernel"])


class EdgesTest(unittest.TestCase):
    def test_external_and_self_edges_are_ignored(self):
        members, edges = A.cargo_edges(meta(a=[("serde", None), ("a", None), ("b", None)], b=[]))
        self.assertEqual(members, {"a", "b"})
        self.assertEqual(edges, [("a", "b", "normal")])

    def test_kinds_are_kept_and_deduplicated(self):
        _, edges = A.cargo_edges(meta(a=[("b", "dev"), ("b", "dev"), ("b", "build")], b=[]))
        self.assertEqual(edges, [("a", "b", "build"), ("a", "b", "dev")])

    def test_package_without_dependencies_key(self):
        members, edges = A.cargo_edges({"packages": [{"name": "solo"}]})
        self.assertEqual((members, edges), ({"solo"}, []))


class JudgeTest(unittest.TestCase):
    def test_downward_edges_pass(self):
        self.assertEqual(judge(mid=[("low", None)], root=[("mid", None), ("low", "dev")], low=[]), [])

    def test_upward_edge_fails(self):
        out = judge(low=[("mid", None)], mid=[])
        self.assertEqual(len(out), 1)
        self.assertIn("upward edge R0 -> R1", out[0])

    def test_same_rank_follows_listed_order(self):
        self.assertEqual(judge(low2=[("low", None)], low=[]), [])
        out = judge(low=[("low2", None)], low2=[])
        self.assertIn("against the listed order", out[0])

    def test_lateral_rank_forbids_siblings(self):
        out = judge(app2=[("app1", None)], app1=[])
        self.assertIn("lateral edge inside R3", out[0])

    def test_dev_only_crate_only_as_dev_dependency(self):
        self.assertEqual(judge(low=[("kit", "dev")], kit=[]), [])
        out = judge(low=[("kit", None)], kit=[])
        self.assertIn("dev-only crate used as a normal dependency", out[0])
        self.assertIn("build dependency", judge(low=[("kit", "build")], kit=[])[0])

    def test_dev_only_crate_may_depend_on_anything(self):
        self.assertEqual(judge(kit=[("root", None), ("low", None)], root=[], low=[]), [])

    def test_unranked_member_is_reported(self):
        out = judge(stray=[("low", None)], low=[])
        self.assertEqual(len(out), 1)
        self.assertIn("crate stray is not ranked", out[0])

    def test_edges_of_unranked_crates_are_not_double_reported(self):
        self.assertEqual(len(judge(stray=[("other", None)], other=[])), 2)


class CliTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        os.makedirs(os.path.join(self.tmp.name, "arch"))
        with open(os.path.join(self.tmp.name, "arch", "modules.toml"), "w") as f:
            f.write('[cargo]\nno_lateral = ["R3"]\ndev_only = ["kit"]\n[cargo.ranks]\nR0 = ["low"]\nR1 = ["mid"]\n')

    def run_cli(self, doc, *extra):
        path = os.path.join(self.tmp.name, "meta.json")
        if doc is not None:
            with open(path, "w") as f:
                json.dump(doc, f)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = A.main(["--cargo", "--root", self.tmp.name, "--metadata", path] + list(extra))
        return rc, out.getvalue(), err.getvalue()

    def test_clean_graph_exits_zero(self):
        rc, out, _ = self.run_cli(meta(mid=[("low", None)], low=[]))
        self.assertEqual(rc, 0)
        self.assertIn("archlint --cargo OK: 2 crates, 1 edges", out)

    def test_quiet_suppresses_the_ok_line(self):
        rc, out, _ = self.run_cli(meta(mid=[("low", None)], low=[]), "-q")
        self.assertEqual((rc, out), (0, ""))

    def test_violation_exits_one(self):
        rc, out, _ = self.run_cli(meta(low=[("mid", None)], mid=[]))
        self.assertEqual(rc, 1)
        self.assertIn("cargo violation: low -> mid (normal): upward edge R0 -> R1", out)

    def test_missing_metadata_file_exits_two(self):
        rc, _, err = self.run_cli(None)
        self.assertEqual(rc, 2)
        self.assertIn("archlint --cargo:", err)

    def test_malformed_metadata_exits_two(self):
        rc, _, err = self.run_cli({"no_packages": 1})
        self.assertEqual(rc, 2)
        self.assertIn("archlint --cargo:", err)


if __name__ == "__main__":
    unittest.main()
