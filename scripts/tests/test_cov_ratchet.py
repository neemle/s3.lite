"""Unit tests of scripts/cov_lib.py and scripts/cov_ratchet.py:  python -m unittest discover -s scripts/tests"""
import io
import json
import glob
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import cov_lib  # noqa: E402
import cov_ratchet as R  # noqa: E402

MAP_TOML = """
[meta]
fallback = "root"
[crates.alpha]
paths = ["src/alpha", "src/util/a_one"]   # trailing comment
[crates.beta]
paths = ["src/beta*", "src/alpha/special"]
tags = ["x", "y",
        "z"]
"""


def kind(c, t):
    return {"covered": c, "count": t}


def export_json(files):
    """files: {path: (lines(c,t), functions(c,t), regions(c,t)[, branches(c,t)])} -> llvm-cov export document."""
    ents = []
    for name, vals in files.items():
        br = vals[3] if len(vals) > 3 else (0, 0)
        ents.append({"filename": name, "summary": {"lines": kind(*vals[0]), "functions": kind(*vals[1]), "regions": kind(*vals[2]), "branches": kind(*br)}})
    return {"type": "llvm.coverage.json.export", "data": [{"files": ents, "totals": {}}]}


class Env:
    """Temp repo root with a crate map, a baseline dir and a measurement writer."""

    def __init__(self, tc):
        self.tmp = tempfile.TemporaryDirectory()
        tc.addCleanup(self.tmp.cleanup)
        self.root = self.tmp.name
        self.base = os.path.join(self.root, "arch", "coverage")
        os.makedirs(self.base)
        self.map = os.path.join(self.base, "crate_map.toml")
        with open(self.map, "w", encoding="utf-8") as f:
            f.write(MAP_TOML)

    def measure(self, files, name="m.json"):
        p = os.path.join(self.root, name)
        with open(p, "w", encoding="utf-8") as f:
            json.dump(export_json(files), f)
        return p

    def baseline(self, crate):
        with open(os.path.join(self.base, crate + ".json"), encoding="utf-8") as f:
            return json.load(f)

    def src(self, rel, text):
        p = os.path.join(self.root, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)

    def run(self, *argv):
        out = io.StringIO()
        args = R.build_parser().parse_args(["--baseline-dir", self.base, "--map", self.map, "--repo-root", self.root] + list(argv))
        fn = {"check": R.cmd_check, "update": R.cmd_update, "gate": R.cmd_gate, "status": R.cmd_status, "attribute": R.cmd_attribute}[args.cmd]
        return fn(args, out), out.getvalue()


class TomlTest(unittest.TestCase):
    def test_tables_arrays_comments(self):
        d = cov_lib.mini_toml(MAP_TOML)
        self.assertEqual(d["meta"]["fallback"], "root")
        self.assertEqual(d["crates"]["alpha"]["paths"], ["src/alpha", "src/util/a_one"])
        self.assertEqual(d["crates"]["beta"]["tags"], ["x", "y", "z"])

    def test_scalars_and_inline_table(self):
        d = cov_lib.mini_toml('a = 3\nb = true\nc = 1.5\nd = { k = "v#", n = 2 }\n')
        self.assertEqual((d["a"], d["b"], d["c"], d["d"]), (3, True, 1.5, {"k": "v#", "n": 2}))

    def test_array_of_tables_rejected(self):
        with self.assertRaises(ValueError):
            cov_lib.mini_toml("[[x]]\n")
        with self.assertRaises(ValueError):
            cov_lib.mini_toml("nonsense\n")

    def test_real_crate_map_parses(self):
        cmap = cov_lib.CrateMap.load()
        self.assertEqual(cmap.crate_of("crates/s3lite-sio/src/lib.rs"), "s3lite-sio")
        self.assertEqual(cmap.crate_of("crates/s3lite-kernel/src/lib.rs"), "s3lite-kernel")
        self.assertEqual(cmap.crate_of("crates/s3lite-types/src/domain/types/hasher.rs"), "s3lite-types")
        self.assertEqual(cmap.crate_of("crates/s3lite-services/src/first_start/spec.rs"), "s3lite-services")
        self.assertEqual(cmap.crate_of("crates/s3lite-app/src/cmd/server_main/part_04_server_main.rs"), "s3lite-app")  # composition root
        self.assertEqual(cmap.crate_of("crates/s3lite-app/src/cmd/boot.rs"), "s3lite-app")
        self.assertEqual(cmap.crate_of("src/main.rs"), "s3lite")  # the trivial binary falls back to the root
        for name, ent in cmap.crates.items():
            self.assertIn(ent["status"], ("extracted", "mapped", "provisional"), name)
            if ent["status"] == "extracted":
                # extracted crates live in crates/<name>/ and need no path stems; the directory must exist
                self.assertEqual(ent["paths"], [], name)
                self.assertTrue(os.path.isdir(os.path.join(cov_lib.ROOT, "crates", name)), name)
            else:
                self.assertTrue(ent["paths"], name)
                for stem in ent["paths"]:
                    base = os.path.join(cov_lib.ROOT, stem.rstrip("*"))
                    self.assertTrue(os.path.exists(base) or os.path.exists(base + ".rs") or glob.glob(base + "*"), stem)


class CrateMapTest(unittest.TestCase):
    def setUp(self):
        self.m = cov_lib.CrateMap(cov_lib.mini_toml(MAP_TOML))

    def test_longest_stem_wins_and_boundaries(self):
        c = self.m.crate_of
        self.assertEqual(c("src/alpha/x.rs"), "alpha")
        self.assertEqual(c("src/alpha.rs"), "alpha")
        self.assertEqual(c("src/alpha/special/y.rs"), "beta")
        self.assertEqual(c("src/alphabet/x.rs"), "root")  # stem without * is a path boundary, not a string prefix

    def test_glob_prefix(self):
        self.assertEqual(self.m.crate_of("src/beta_two.rs"), "beta")
        self.assertEqual(self.m.crate_of("src/beta/q.rs"), "beta")

    def test_fallback_workspace_and_foreign_paths(self):
        self.assertEqual(self.m.crate_of("src/zzz/q.rs"), "root")
        self.assertEqual(self.m.crate_of("crates/s3lite-x/src/a.rs"), "s3lite-x")
        self.assertIsNone(self.m.crate_of(".check/cov/slice/a/lib.rs"))
        self.assertIsNone(self.m.crate_of("tests/it.rs"))

    def test_module_path(self):
        self.assertEqual(self.m.module_path("src/pkg/sys"), ["pkg", "sys"])
        self.assertEqual(self.m.module_path("src/pkg/sys.rs"), ["pkg", "sys"])
        self.assertEqual(self.m.module_path("src/sio"), ["sio"])

    def test_norm_path_and_percent(self):
        self.assertEqual(cov_lib.norm_path("/work/src/a.rs"), "src/a.rs")
        self.assertEqual(cov_lib.norm_path("C:\\r\\src\\a.rs", "C:\\r"), "src/a.rs")
        self.assertEqual(cov_lib.percent(0, 0), 100.0)
        self.assertEqual(cov_lib.percent(1, 4), 25.0)


class SourceScanTest(unittest.TestCase):
    def test_inline_test_blocks_cut_with_braces_in_strings_and_comments(self):
        src = 'fn a() { x.unwrap(); }\n#[cfg(test)]\nmod t {\n  // }\n  fn b() { let s = "}}"; y.unwrap(); z.expect("m"); }\n}\nfn c() { w.expect("q") }\n'
        prod, n = R.split_test_blocks(src)
        self.assertEqual(n, 1)
        self.assertNotIn("y.unwrap", prod)
        self.assertIn("x.unwrap", prod)
        self.assertIn("w.expect", prod)

    def test_two_blocks_and_pub_crate(self):
        src = "#[cfg(test)]\npub(crate) mod a { fn f() {} }\nfn p() {}\n#[cfg(test)] mod b { mod inner { } }\n"
        prod, n = R.split_test_blocks(src)
        self.assertEqual(n, 2)
        self.assertIn("fn p()", prod)

    def test_raw_strings_chars_lifetimes(self):
        src = "fn f<'a>(x: &'a str) -> char { let _ = r#\"}\"#; '}' }\n#[cfg(test)]\nmod t { fn g() { '{'; } }\nfn h() { 1.unwrap_or(2); }\n"
        prod, n = R.split_test_blocks(src)
        self.assertEqual(n, 1)
        self.assertIn("fn h()", prod)

    def test_block_comment_and_escaped_quote(self):
        src = '/* #[cfg(test)] mod no { } */ fn a() { let _ = "\\"}"; }\n'
        prod, n = R.split_test_blocks(src)
        self.assertEqual(n, 0)
        self.assertIn("fn a()", prod)

    def test_scan_sources_counts_and_skips_missing(self):
        env = Env(self)
        env.src("src/alpha/a.rs", 'fn a() { a.unwrap(); b.expect("x"); }\n#[cfg(test)]\nmod t { fn x() { c.unwrap(); } }\n')
        self.assertEqual(R.scan_sources(env.root, ["src/alpha/a.rs", "src/alpha/gone.rs"]), (1, 2))


def totals(l, f, r, b=(0, 0)):
    return {"lines": {"covered": l[0], "total": l[1]}, "functions": {"covered": f[0], "total": f[1]},
            "regions": {"covered": r[0], "total": r[1]}, "branches": {"covered": b[0], "total": b[1]}}


def base_doc(l, f, r, b=(0, 0), gate=None, files=None):
    t = totals(l, f, r, b)
    doc = {k: R.kind_doc(v) for k, v in t.items()}
    doc.update({"gate": gate, "files": files if files is not None else {}})
    return doc


def pf(l, f, r, b=(0, 0)):
    return totals(l, f, r, b)


class CompareTest(unittest.TestCase):
    def test_equal_and_improved_pass(self):
        base = base_doc((8, 10), (4, 5), (6, 8))
        self.assertEqual(R.compare(base, totals((8, 10), (4, 5), (6, 8)), {})[0], [])
        self.assertEqual(R.compare(base, totals((9, 10), (5, 5), (8, 8)), {})[0], [])

    def test_percent_drop_fails(self):
        base = base_doc((8, 10), (4, 5), (6, 8))
        fails, _ = R.compare(base, totals((7, 10), (4, 5), (6, 8)), {})
        self.assertTrue(any(f.startswith("lines: coverage dropped 80.00% -> 70.00%") for f in fails), fails)

    def test_uncovered_rise_fails_even_if_ratio_improves(self):
        base = base_doc((8, 10), (4, 5), (6, 8))
        fails, _ = R.compare(base, totals((98, 110), (4, 5), (6, 8)), {})  # 89% > 80% but uncovered 2 -> 12
        self.assertEqual([f for f in fails if "dropped" in f], [])
        self.assertTrue(any("lines: uncovered rose 2 -> 12" in f for f in fails), fails)

    def test_removing_uncovered_code_passes(self):
        base = base_doc((8, 10), (4, 5), (6, 8))
        self.assertEqual(R.compare(base, totals((8, 9), (4, 5), (6, 8)), {})[0], [])

    def test_new_file_must_start_at_100(self):
        base = base_doc((8, 10), (4, 5), (6, 8), files={"src/a.rs": {}})
        cur = totals((18, 20), (9, 10), (14, 16))
        fails, _ = R.compare(base, cur, {"src/a.rs": pf((8, 10), (4, 5), (6, 8)), "src/new.rs": pf((10, 10), (5, 5), (8, 8))})
        self.assertEqual(fails, [])
        fails, _ = R.compare(base, cur, {"src/a.rs": pf((8, 10), (4, 5), (6, 8)), "src/new.rs": pf((9, 10), (5, 5), (8, 8))})
        self.assertEqual(fails, ["new file src/new.rs below 100% (lines 9/10)"])

    def test_removed_file_is_a_note(self):
        base = base_doc((8, 10), (4, 5), (6, 8), files={"src/a.rs": {}, "src/old.rs": {}})
        fails, notes = R.compare(base, totals((8, 10), (4, 5), (6, 8)), {"src/a.rs": pf((8, 10), (4, 5), (6, 8))})
        self.assertEqual(fails, [])
        self.assertEqual(notes, ["file no longer measured: src/old.rs (removed? run update)"])

    def test_gate_100_fails_on_any_gap_and_ignores_baseline(self):
        base = base_doc((8, 10), (4, 5), (6, 8), gate=100)
        fails, _ = R.compare(base, totals((9, 10), (5, 5), (8, 8)), {})
        self.assertEqual(fails, ["lines: gate=100 but 1 of 10 uncovered"])
        self.assertEqual(R.compare(base, totals((10, 10), (5, 5), (8, 8)), {})[0], [])

    def test_branches_stable_vs_nightly(self):
        base = base_doc((10, 10), (5, 5), (8, 8), gate=100)
        ok = totals((10, 10), (5, 5), (8, 8))
        self.assertEqual(R.compare(base, ok, {})[0], [])
        self.assertTrue(R.compare(base, ok, {}, require_branches=True)[0][0].startswith("branches: no branch data"))
        nightly = totals((10, 10), (5, 5), (8, 8), (9, 10))
        self.assertEqual(R.compare(base, nightly, {})[0], ["branches: gate=100 but 1 of 10 uncovered"])
        rb = base_doc((10, 10), (5, 5), (8, 8), (10, 12))
        self.assertTrue(R.compare(rb, totals((10, 10), (5, 5), (8, 8), (9, 12)), {})[0])

    def test_metric_without_baseline_data_is_a_note(self):
        base = base_doc((8, 10), (4, 5), (6, 8))
        _, notes = R.compare(base, totals((8, 10), (4, 5), (6, 8), (3, 4)), {})
        self.assertEqual(notes, ["branches: no baseline data yet (run update)"])

    def test_scan_counts_may_not_rise(self):
        base = dict(base_doc((8, 10), (4, 5), (6, 8)), inline_test_modules=1, unwrap_expect=3)
        cur = totals((8, 10), (4, 5), (6, 8))
        self.assertEqual(R.compare(base, cur, {}, (1, 3))[0], [])
        self.assertEqual(R.compare(base, cur, {}, (0, 2))[0], [])
        fails, _ = R.compare(base, cur, {}, (2, 4))
        self.assertEqual(len(fails), 2)

    def test_top_uncovered_orders_by_lines(self):
        rows = R.top_uncovered({"a": pf((9, 10), (1, 1), (1, 1)), "b": pf((5, 10), (0, 1), (0, 2)), "c": pf((1, 1), (1, 1), (1, 1))}, 5)
        self.assertEqual([r[3] for r in rows], ["b", "a"])


class CommandTest(unittest.TestCase):
    FILES = {"/work/src/alpha/a.rs": ((8, 10), (4, 5), (6, 8)), "/work/src/alpha/b.rs": ((10, 10), (2, 2), (4, 4)),
             "/work/src/beta_x.rs": ((1, 2), (1, 1), (1, 2)), "/work/.check/cov/slice/lib.rs": ((0, 5), (0, 1), (0, 1))}

    def test_update_check_roundtrip_and_regression(self):
        env = Env(self)
        m = env.measure(self.FILES)
        rc, out = env.run("check", m, "--crate", "alpha")
        self.assertEqual(rc, 1)
        self.assertIn("no baseline", out)
        self.assertEqual(env.run("check", m, "--crate", "alpha", "--allow-missing")[0], 0)
        rc, out = env.run("update", m, "--crate", "alpha")
        self.assertEqual(rc, 0, out)
        doc = env.baseline("alpha")
        self.assertEqual((doc["lines"]["covered"], doc["lines"]["total"], doc["lines"]["uncovered"]), (18, 20, 2))
        self.assertEqual(sorted(doc["files"]), ["src/alpha/a.rs", "src/alpha/b.rs"])  # stub lib.rs and beta files not attributed
        rc, out = env.run("check", m, "--crate", "alpha")
        self.assertEqual(rc, 0, out)
        self.assertIn("gap to 100: 10.00 pp", out)
        worse = dict(self.FILES, **{"/work/src/alpha/a.rs": ((7, 10), (4, 5), (6, 8))})
        rc, out = env.run("check", env.measure(worse, "w.json"), "--crate", "alpha")
        self.assertEqual(rc, 1)
        self.assertIn("FAIL lines: coverage dropped", out)
        rc, out = env.run("update", env.measure(worse, "w.json"), "--crate", "alpha")
        self.assertEqual(rc, 1)
        self.assertIn("refusing to lower", out)
        self.assertEqual(env.run("update", env.measure(worse, "w.json"), "--crate", "alpha", "--force")[0], 0)

    def test_check_without_crate_covers_all_attributed_crates(self):
        env = Env(self)
        m = env.measure(self.FILES)
        rc, out = env.run("check", m, "--allow-missing")
        self.assertEqual(rc, 0)
        self.assertIn("crate alpha", out)
        self.assertIn("crate beta", out)
        self.assertNotIn("crate None", out)
        rc, out = env.run("attribute", m)
        self.assertEqual(rc, 0)
        self.assertIn("alpha", out)

    def test_exempt_requires_reason_and_removes_file(self):
        env = Env(self)
        m = env.measure(self.FILES)
        self.assertEqual(env.run("update", m, "--crate", "alpha", "--exempt", "src/alpha/a.rs=")[0], 2)
        self.assertEqual(env.run("update", m, "--crate", "alpha", "--exempt", "src/alpha/a.rs=only tests")[0], 0)
        doc = env.baseline("alpha")
        self.assertEqual(sorted(doc["files"]), ["src/alpha/b.rs"])
        self.assertEqual(doc["lines"]["percent"], 100.0)

    def test_gate_switch_and_status_flag(self):
        env = Env(self)
        m = env.measure(self.FILES)
        env.run("update", m, "--crate", "alpha")
        rc, out = env.run("gate", "--crate", "alpha", "100")
        self.assertEqual(rc, 1)
        self.assertIn("refusing gate=100", out)
        self.assertEqual(env.run("gate", "--crate", "alpha", "100", "--force")[0], 0)
        rc, out = env.run("status")
        self.assertIn("GATE=100", out)
        self.assertIn("no baseline yet (1): beta", out)
        rc, out = env.run("check", m, "--crate", "alpha")
        self.assertEqual(rc, 1)
        self.assertIn("GATE=100", out)
        self.assertIn("gate=100 but 2 of 20 uncovered", out)
        self.assertEqual(env.run("gate", "--crate", "alpha", "off")[0], 0)
        self.assertEqual(env.run("gate", "--crate", "nobody", "off")[0], 2)

    def test_gate_100_accepted_when_fully_covered(self):
        env = Env(self)
        m = env.measure({"/work/src/alpha/a.rs": ((4, 4), (1, 1), (2, 2))})
        env.run("update", m, "--crate", "alpha")
        self.assertEqual(env.run("gate", "--crate", "alpha", "100")[0], 0)
        self.assertEqual(env.run("check", m, "--crate", "alpha")[0], 0)

    def test_exempt_crate_has_no_baseline_no_gate_and_is_listed(self):
        env = Env(self)
        with open(env.map, "a", encoding="utf-8") as f:
            f.write('[crates.gamma]\npaths = ["src/gamma"]\ncoverage = "exempt"\nreason = "thin SDK adapters"\n')
        m = env.measure({"/work/src/gamma/g.rs": ((4, 10), (1, 5), (2, 9))})
        rc, out = env.run("check", m, "--crate", "gamma")
        self.assertEqual(rc, 0)
        self.assertIn("[EXEMPT]  thin SDK adapters", out)
        rc, out = env.run("update", m, "--crate", "gamma")
        self.assertEqual(rc, 0)
        self.assertIn("no baseline is written", out)
        self.assertFalse(os.path.exists(os.path.join(env.base, "gamma.json")))
        rc, out = env.run("gate", "--crate", "gamma", "100")
        self.assertEqual(rc, 2)
        self.assertIn("EXEMPT", out)
        rc, out = env.run("status")
        self.assertIn("gamma                  EXEMPT    thin SDK adapters", out)
        self.assertIn("no baseline yet (2): alpha beta", out)

    def test_exempt_crate_without_a_reason_is_refused(self):
        m = cov_lib.CrateMap(cov_lib.mini_toml('[crates.gamma]\npaths = []\ncoverage = "exempt"\n'))
        with self.assertRaises(ValueError):
            m.exempt_reason("gamma")
        self.assertIsNone(m.exempt_reason("delta"))

    def test_crate_without_files_is_an_error_when_named(self):
        env = Env(self)
        rc, out = env.run("check", env.measure(self.FILES), "--crate", "beta-none")
        self.assertEqual(rc, 1)
        self.assertIn("no measured files", out)
        self.assertEqual(env.run("update", env.measure(self.FILES), "--crate", "beta-none")[0], 2)


if __name__ == "__main__":
    unittest.main()
