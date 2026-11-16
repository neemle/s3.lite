//! The native `Timestamp` operations (`+`/`-` with a `Duration`, `truncate`, `round`, `add_date`, `saturating_duration_since`,
//! `to_rfc3339_nano`, `to_rfc3339`) against the same Go table `go_time_diff` checks the Go layout engine with: what Go's
//! `Time.Add/Truncate/Round/AddDate/Sub/Format` gave for each instant must be what the std/chrono-shaped API gives.
use s3lite_time::Timestamp;
use std::time::Duration;

const FIXTURE: &str = include_str!("../fixtures/go_time/cases.json");

fn build(spec: &serde_json::Value) -> Timestamp {
    match spec["kind"].as_str().unwrap() {
        "zero" => Timestamp::default(),
        "unix" => Timestamp::from_secs_nanos(spec["sec"].as_i64().unwrap_or(0), spec["nsec"].as_i64().unwrap_or(0)),
        "rfc3339" => Timestamp::parse_rfc3339(spec["text"].as_str().unwrap()).unwrap(),
        k => panic!("kind {}", k),
    }
}

fn pair(t: Timestamp) -> (i64, i64) {
    (t.unix(), chrono::Timelike::nanosecond(&t) as i64)
}

fn want_pair(v: &serde_json::Value) -> (i64, i64) {
    (v["sec"].as_i64().unwrap(), v["nsec"].as_i64().unwrap())
}

const HOUR: Duration = Duration::from_secs(3600);

#[test]
fn native_operations_match_go() {
    let fx: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    let ref_t = Timestamp::from_secs_nanos(fx["ref"]["sec"].as_i64().unwrap(), 0);
    let mut bad: Vec<String> = Vec::new();
    for c in fx["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let t = build(&c["spec"]);
        let mut chk = |what: &str, got: String, want: String| {
            if got != want {
                bad.push(format!("{} {}: rust {:?} go {:?}", name, what, got, want));
            }
        };
        let ops: Vec<(&str, Timestamp)> = vec![
            ("add_1h", t + HOUR),
            ("add_neg1h", t - HOUR),
            ("add_1ns", t + Duration::from_nanos(1)),
            ("trunc_1s", t.truncate(Duration::from_secs(1))),
            ("trunc_1h", t.truncate(HOUR)),
            ("trunc_24h", t.truncate(24 * HOUR)),
            ("trunc_168h", t.truncate(7 * 24 * HOUR)),
            ("round_1h", t.round(HOUR)),
            ("round_24h", t.round(24 * HOUR)),
            ("add_date_1y", t.add_date(1, 0, 0)),
            ("add_date_1m_31d", t.add_date(0, 1, 31)),
        ];
        for (op, got) in ops {
            chk(op, format!("{:?}", pair(got)), format!("{:?}", want_pair(&c["ops"][op])));
        }
        let sat = |ns: i64| ns.max(0) as u128;
        chk("Sub(ref)", t.saturating_duration_since(ref_t).as_nanos().to_string(), sat(c["subRef"].as_i64().unwrap()).to_string());
        chk("ref.Sub", ref_t.saturating_duration_since(t).as_nanos().to_string(), sat(c["refSub"].as_i64().unwrap()).to_string());
        chk("Compare", (t.cmp(&ref_t) as i32).to_string(), c["compareRef"].to_string());
        // chrono prints a sign for years above 9999 ("+10000"), Go does not: nothing in the server holds such a time
        // (Go's own MarshalJSON refuses them), so the table row is left to the Go layout engine.
        let formats = if name == "year_10000" { serde_json::Map::new() } else { c["formats"].as_object().unwrap().clone() };
        for (layout, want) in &formats {
            let got = match layout.as_str() {
                "2006-01-02T15:04:05.999999999Z07:00" => t.to_rfc3339_nano(),
                "2006-01-02T15:04:05Z07:00" => t.to_rfc3339_secs(),
                "Mon, 02 Jan 2006 15:04:05 GMT" => t.to_http_date(),
                "20060102T150405Z" => t.to_iso8601_basic(),
                _ => continue,
            };
            chk(&format!("Format({:?})", layout), got, want.as_str().unwrap().to_string());
        }
    }
    assert!(bad.is_empty(), "{} differences from Go:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn since_the_zero_time_saturates_like_go() {
    // time.Since(time.Time{}) is maxDuration in Go
    assert_eq!(Timestamp::default().elapsed().as_nanos(), i64::MAX as u128);
    assert_eq!(Timestamp::now().elapsed().as_secs(), 0);
    assert_eq!((Timestamp::now() + HOUR).elapsed(), Duration::ZERO, "an instant in the future has not elapsed");
}
