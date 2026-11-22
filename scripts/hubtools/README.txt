Hub-port tooling of DOS-101..106 (worker hub-ports, 2026-11-22). Run from the repository root; HUBS_REPO overrides the root.
 sigs.py <Type> <src-dir>       signatures of all `impl Type` methods (json)      usage.py <sigs.json> <group,...>  external callers per method
 gentraits.py / genimpl.py / gennull.py   traits from a groups json, forwarding impl, null object
 movecrate.py <short> "<desc>" <stem>...   move core stems into a new hub crate above the core
 pullback.py / pullimpls.py / cutitem.py / extractimpl.py   pull items and impl blocks across the crate boundary
 widen.py <check.json>          widen what the compiler says is private;  applysugg.py / fixwarn.py   clear warnings (exact tree only)
 rekey.py <base>                re-key the coverage and clippy baselines;  prunedeps.py <crate>  drop unused dependencies;  errs.py <check.json>  error digest
 rewrite.py <spec.json>         regex rewrites over the sources
Added by the second hub-ports worker (hub-ports-2, 2026-11-22/23):
 stemgraph.py [scc|indeg|in <stems>|out <stems>]   stem dependency graph of the core namespace (top-level items only), strongly connected components
 addstems.py <short> <stem>...                       move more stems (with their lowered/cmd_<stem>* parts) into an existing hub crate
 lowback.py <short> <lowered-name>...                move lowered parts of a hub crate back into the core
 show.py <check.json> <substring> [n]                rendered compiler errors that contain a substring
 rekey2.py <base-commit>                             re-key the coverage and clippy baselines from the renames git detects (any crate to any crate)
 applysugg.py env SKIP=a,b                           files whose name contains one of the comma separated words are left alone
Method used for a context that sits in the cycle (replication, the pool engine, the IAM store): move the stems above the core, check the core
(`cargo check -p s3lite-service-core --lib`) and read the errors: a name the core still needs is either vocabulary (pullback.py into a core file
<hub>_types.rs, pullimpls.py for the impl blocks) or behaviour (a narrow trait in the core hub_ports, implemented in the hub crate, reached through a
`Svc<dyn Handle>` slot of the process state); then check the hub crate (widen.py for the visibility), then the workspace, then the tests.
