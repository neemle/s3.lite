Hub-port tooling of DOS-101..106 (worker hub-ports, 2026-11-22). Run from the repository root; HUBS_REPO overrides the root.
 sigs.py <Type> <src-dir>       signatures of all `impl Type` methods (json)      usage.py <sigs.json> <group,...>  external callers per method
 gentraits.py / genimpl.py / gennull.py   traits from a groups json, forwarding impl, null object
 movecrate.py <short> "<desc>" <stem>...   move core stems into a new hub crate above the core
 pullback.py / pullimpls.py / cutitem.py / extractimpl.py   pull items and impl blocks across the crate boundary
 widen.py <check.json>          widen what the compiler says is private;  applysugg.py / fixwarn.py   clear warnings (exact tree only)
 rekey.py <base>                re-key the coverage and clippy baselines;  prunedeps.py <crate>  drop unused dependencies;  errs.py <check.json>  error digest
 rewrite.py <spec.json>         regex rewrites over the sources
