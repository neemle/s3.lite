"""Unit tests of scripts/cov_slice.py:  python -m unittest discover -s scripts/tests"""
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import cov_lib  # noqa: E402
import cov_slice as S  # noqa: E402

MANIFEST = """[package]
name = "x"

[dependencies]
anyhow = "1"
serde = { version = "1", features = ["derive"] }
http = "1"
base64 = "0.22"

[dev-dependencies]
hex = "0.4"

[target.'cfg(unix)'.dependencies]
nix = { version = "0.29", features = ["fs"] }

[features]
default = []
kafka = []
heavy = ["dep:http"]
"""

PRELUDE = """//! Shared imports.
pub use std::sync::Arc;
// Go time methods.
pub use crate::vendor::time::GoTime;
pub use base64::Engine as _;
pub type Result<T> = std::result::Result<T, anyhow::Error>;
"""

def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


MAP = """[meta]
fallback = "root"
[crates.c-one]
paths = ["src/one", "src/pkg/two", "src/pkg/two/inner"]
slice_deps = ["serde"]
[crates.c-glob]
paths = ["src/cmd/x*"]
[crates.c-both]
paths = ["src/both"]
"""


class PureTest(unittest.TestCase):
    def test_module_tree_nests_and_uses_absolute_paths(self):
        out = S.module_tree([(["sio"], "src/sio/mod.rs"), (["domain", "policy"], "src/domain/policy/mod.rs"), (["domain", "auth"], "src/domain/auth.rs")], "/work/")
        self.assertEqual(out, 'pub mod domain {\n    #[path = "/work/src/domain/auth.rs"]\n    pub mod auth;\n    #[path = "/work/src/domain/policy/mod.rs"]\n    pub mod policy;\n}\n#[path = "/work/src/sio/mod.rs"]\npub mod sio;\n')

    def test_trim_prelude_drops_crate_reexports_with_their_comments(self):
        out = S.trim_prelude(PRELUDE)
        self.assertNotIn("crate::", out.replace("pub type Result", ""))
        self.assertNotIn("Go time methods", out)
        self.assertIn("//! Shared imports.", out)
        self.assertIn("pub use base64::Engine as _;", out)

    def test_root_dependencies_sections(self):
        deps = S.root_dependencies(MANIFEST)
        self.assertEqual(deps["anyhow"], ("[dependencies]", 'anyhow = "1"'))
        self.assertEqual(deps["hex"][0], "[dev-dependencies]")
        self.assertEqual(deps["nix"][0], "[target.'cfg(unix)'.dependencies]")
        self.assertNotIn("kafka", deps)
        self.assertNotIn("name", deps)

    def test_detect_deps_ignores_path_segments(self):
        texts = ["use anyhow::Result;\nlet x = crate::vendor::http::Foo;\nuse super::base64::x;\nextern crate hex;\nserde_json::json!{}"]
        self.assertEqual(S.detect_deps(texts, ["anyhow", "http", "base64", "hex", "serde", "serde-json"]), {"anyhow", "hex", "serde-json"})

    def test_manifest_features_only_plain(self):
        self.assertEqual(S.manifest_features(MANIFEST), ["default = []", "kafka = []"])


class BuildTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = self.tmp.name
        self.cmap = cov_lib.CrateMap(cov_lib.mini_toml(MAP))
        self.write("Cargo.toml", MANIFEST)
        self.write("Cargo.lock", "# lock\n")
        self.write("src/prelude.rs", PRELUDE)
        self.write("src/lib.rs", "#![allow(unused)]\npub mod one;\n")
        self.write("src/one/mod.rs", "use crate::prelude::*;\nuse anyhow::bail;\nmod part;\n")
        self.write("src/one/part.rs", "fn f() { let _ = hex::encode([1]); }\n")
        self.write("src/pkg/two.rs", "fn g() {}\n")
        self.write("src/pkg/two/inner.rs", "fn h() {}\n")

    def write(self, rel, text):
        p = os.path.join(self.root, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)

    def build(self, crate="c-one"):
        out = os.path.join(self.root, "out")
        return S.build_slice(crate, self.root, out, "/work", self.cmap), out

    def test_slice_files(self):
        # src/pkg/two exists as file AND directory -> refused
        with self.assertRaises(ValueError) as cm:
            self.build()
        self.assertIn("file and directory", str(cm.exception))
        os.remove(os.path.join(self.root, "src/pkg/two.rs"))
        self.write("src/pkg/two/mod.rs", "mod inner;\n")
        info, out = self.build()
        self.assertEqual(info["mounts"], [(["one"], "src/one/mod.rs"), (["pkg", "two"], "src/pkg/two/mod.rs")])  # pkg::two::inner is inside pkg::two
        lib = read(os.path.join(out, "lib.rs"))
        self.assertIn("#![allow(unused)]", lib)
        self.assertIn('#[path = "/work/src/one/mod.rs"]\npub mod one;', lib)
        self.assertIn("pub mod pkg {", lib)
        self.assertNotIn("GoTime", lib)
        toml = read(os.path.join(out, "Cargo.toml"))
        self.assertIn("[workspace]", toml)
        self.assertIn('anyhow = "1"', toml)
        self.assertIn("hex = ", toml)  # used in the sources, listed under dev-dependencies of the root
        self.assertIn("serde = {", toml)  # via slice_deps
        self.assertIn("kafka = []", toml)
        self.assertNotIn("http", toml)
        self.assertNotIn("nix", toml)
        self.assertEqual(read(os.path.join(out, "Cargo.lock")), "# lock\n")

    def test_glob_crate_and_unknown_crate_refused(self):
        with self.assertRaises(SystemExit):
            self.build("c-glob")
        with self.assertRaises(SystemExit):
            self.build("nope")

    def test_missing_source_stem(self):
        self.cmap.crates["c-one"]["paths"] = ["src/missing"]
        with self.assertRaises(ValueError):
            self.build()

    def test_bad_slice_dep(self):
        self.cmap.crates["c-one"]["slice_deps"] = ["nonexistent"]
        os.remove(os.path.join(self.root, "src/pkg/two.rs"))
        self.write("src/pkg/two/mod.rs", "")
        with self.assertRaises(SystemExit):
            self.build()

    def test_main_reports_refusal_and_success(self):
        self.write("map.toml", MAP)
        argv = ["c-one", "--out", os.path.join(self.root, "o"), "--repo-root", self.root, "--map", os.path.join(self.root, "map.toml")]
        self.assertEqual(S.main(argv), 2)  # pkg/two is file + directory
        os.remove(os.path.join(self.root, "src/pkg/two.rs"))
        self.write("src/pkg/two/mod.rs", "")
        self.assertEqual(S.main(argv), 0)


if __name__ == "__main__":
    unittest.main()
