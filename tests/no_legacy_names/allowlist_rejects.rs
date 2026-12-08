use crate::allow_baseline::{ignored, load_allow, parse_allow, residual, scan_all, words};

#[test]
fn allowlist_accepts_contracts_and_rejects_brand_text() {
    let allow = load_allow();
    let w = words();
    let legacy_word = concat!("mi", "nio");
    let other_word = concat!("si", "lo");
    let rules_for = |path: &str| allow.rules.iter().filter(|rule| rule.path.is_match(path)).collect::<Vec<_>>();
    let good = [
        format!("x-{legacy_word}-source-mtime"),
        format!("GET /{legacy_word}/admin/v3/info"),
        format!(".{legacy_word}.sys/format.json"),
        format!("arn:{legacy_word}:sqs::1:webhook"),
        format!("// Copyright (c) 2015-2024 {}, Inc.", concat!("Mi", "nIO")),
    ];
    let notice = good.last().expect("the licence notice is listed");
    assert_eq!(residual(notice, &rules_for("src/cmd/x.rs"), &w), 0, "{} must pass", notice);
    // the contracts of the original product are allowed in the ops scripts only; the sources derive them from the vendor name
    for line in &good {
        assert_eq!(residual(line, &rules_for("scripts/smoke/x.sh"), &w), 0, "{} must pass in scripts", line);
    }
    for line in &good[..good.len() - 1] {
        assert!(residual(line, &rules_for("src/cmd/x.rs"), &w) > 0, "{} must fail in sources", line);
    }
    // the legacy variable names are an allowed contract in the ops scripts only, never in the sources
    let var = format!("{}_ROOT_USER", legacy_word.to_uppercase());
    assert_eq!(residual(&var, &rules_for("scripts/ops_smoke.sh"), &w), 0, "{} must pass in scripts", var);
    assert!(residual(&var, &rules_for("crates/s3lite-api/src/x.rs"), &w) > 0, "{} must fail in sources", var);
    let bad = [
        format!("// {} server", concat!("Mi", "nIO")),
        format!("{legacy_word}MetaBucket"),
        format!("let c = {legacy_word}::Core::new();"),
        format!("use crate::{legacy_word}_go as {legacy_word};"),
        format!("the {other_word} crate"),
        format!("{}::bootstrap", other_word),
    ];
    for line in &bad {
        assert!(residual(line, &rules_for("src/cmd/x.rs"), &w) > 0, "{} must fail", line);
    }
}

#[test]
fn rule_parser_rejects_incomplete_lines() {
    let test_catch_unwind = std::panic::catch_unwind(|| parse_allow("K99 ## .* ## x"));
    assert!(test_catch_unwind.is_err());
    let allow = parse_allow("# comment\n\nEXEMPT ## ^a/ ## - ## why\nK01 ## .* ## foo ## why\n");
    assert_eq!((allow.rules.len(), allow.exempt.len()), (1, 1));
    assert_eq!(allow.rules[0].id, "K01");
}

#[test]
fn ignore_patterns_cover_the_walk_fallback() {
    let pats = vec!["/target*/".to_string(), "*.log".to_string(), "node_modules/".to_string(), "/shim-*.json".to_string(), "/go-src/".to_string()];
    assert!(ignored("target-x/debug/a", &pats));
    assert!(ignored("a/b.log", &pats));
    assert!(ignored("web/app/node_modules/x", &pats));
    assert!(ignored("shim-slices.json", &pats));
    assert!(ignored("go-src/a.go", &pats));
    assert!(!ignored("src/lib.rs", &pats));
}

/// `cargo test --test no_legacy_names -- --ignored --nocapture` prints rule usage and the largest offenders.
#[test]
#[ignore]
fn legacy_names_report() {
    let allow = load_allow();
    let scan = scan_all(&allow);
    for rule in &allow.rules {
        println!("{:5} {:7} {}", rule.id, scan.hits.get(&rule.id).copied().unwrap_or(0), rule.reason);
    }
    let mut top: Vec<_> = scan.files.iter().collect();
    top.sort_by(|test_top, rhs| rhs.1.cmp(test_top.1));
    for (file, n) in top.iter().take(40) {
        println!("{:6} {}", n, file);
    }
    println!("total {} in {} files, {} path names", scan.files.values().sum::<usize>(), scan.files.len(), scan.paths.len());
}
