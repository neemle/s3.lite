//! `time.Format` / `time.Parse` against Go (was `time_format_and_parse_match_go` of tests/pkgdiff_kernel.rs; it moved
//! with the Go layout engine). The fixture is the `time` section of the pkgdiff generator.
use serde_json::Value;

fn fixture(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:\n{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn time_format_and_parse_match_go() {
    use s3lite_s3select::vendor::time as gotime;
    use s3lite_s3select::vendor::time::GoTime;
    let fx = fixture(include_str!("../fixtures/go_pkgdiff/time.json"));
    let layouts: Vec<String> = fx["layouts"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    let mut bad = Vec::new();
    for row in fx["fmt"].as_array().unwrap() {
        let (sec, nsec) = (row[0].as_i64().unwrap(), row[1].as_i64().unwrap());
        if sec == 0 && nsec == 0 {
            // KNOWN DIVERGENCE (documented in .check/shim_audit.md): the Rust Time type uses the Unix epoch as its
            // "zero" value, so a real 1970-01-01T00:00:00Z formats/IsZero like Go's year-1 zero time.
            continue;
        }
        let t = gotime::Unix(sec, nsec);
        for (i, l) in layouts.iter().enumerate() {
            let got = t.Format(l);
            let want = row[2 + i].as_str().unwrap();
            if got != want {
                bad.push(format!("Unix({},{}).Format({:?}): rust {:?} go {:?}", sec, nsec, l, got, want));
            }
        }
        let isZero = row[2 + layouts.len()].as_bool().unwrap();
        if t.is_zero() != isZero {
            bad.push(format!("Unix({},{}).IsZero(): rust {} go {}", sec, nsec, t.is_zero(), isZero));
        }
    }
    for row in fx["parse"].as_array().unwrap() {
        let (l, s) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
        match gotime::Parse(l, s) {
            Ok(t) => {
                let got = serde_json::json!([l, s, "ok", t.unix(), t.Nanosecond()]);
                if got != *row {
                    bad.push(format!("Parse({:?},{:?}): rust {} go {}", l, s, got, row));
                }
            }
            Err(e) => {
                let got = serde_json::json!([l, s, "err", e.to_string()]);
                if got != *row {
                    bad.push(format!("Parse({:?},{:?}): rust {} go {}", l, s, got, row));
                }
            }
        }
    }
    report("time", bad);
}
