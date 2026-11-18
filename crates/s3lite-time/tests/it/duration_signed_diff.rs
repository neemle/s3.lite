//! The signed `time.Duration` of the port (s3lite_time::SignedDuration) against the real Go `time` package (DOS-83).
//! crates/s3lite-time/tests/fixtures/go_duration/cases.json is produced by scripts/gen_go_duration.sh (tests/fixtures/go_duration/gen/main.go): what
//! time.ParseDuration makes of ~470 strings (negative values, signs, fractions, every unit, the int64 overflow edges and the
//! error texts) and what String / Seconds / Minutes / Hours / Milliseconds / Microseconds / Abs / Truncate / Round give for a
//! table of int64 nanosecond counts. Every line must be identical.
use serde_json::Value;
use s3lite_time::{parse_signed_duration, SignedDuration};

const FIXTURE: &str = include_str!("../fixtures/go_duration/cases.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

// the IEEE bits in hex, like the Go driver prints them
fn go_float(x: f64) -> String {
    format!("{:x}", x.to_bits())
}

#[test]
fn parse_duration_matches_go_including_negative_values() {
    let fx = fixture();
    let cases = fx["parse"].as_array().unwrap();
    assert!(cases.len() > 400);
    let mut bad = Vec::new();
    let mut negatives = 0;
    for c in cases {
        let input = c["in"].as_str().unwrap();
        let got = parse_signed_duration(input);
        if c["ok"].as_bool().unwrap() {
            let want: i64 = c["ns"].as_str().unwrap().parse().unwrap();
            negatives += (want < 0) as usize;
            match got {
                Ok(d) if d.as_nanos() == want && d.to_string() == c["str"].as_str().unwrap() => {}
                other => bad.push(format!("{:?}: go {} ({}) rust {:?}", input, want, c["str"], other.map(|d| (d.0, d.to_string())))),
            }
        } else {
            match got {
                Err(e) if e.to_string() == c["err"].as_str().unwrap() => {}
                other => bad.push(format!("{:?}: go error {:?} rust {:?}", input, c["err"], other.map(|d| d.0).map_err(|e| e.to_string()))),
            }
        }
    }
    assert!(negatives > 50, "the table holds negative durations");
    assert!(bad.is_empty(), "{} of {} differ from Go:\n{}", bad.len(), cases.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn duration_methods_match_go() {
    let fx = fixture();
    let mut bad = Vec::new();
    for c in fx["ops"].as_array().unwrap() {
        let ns: i64 = c["ns"].as_str().unwrap().parse().unwrap();
        let d = SignedDuration(ns);
        let mut got = vec![
            ("String", d.to_string(), c["str"].as_str().unwrap().to_string()),
            ("Seconds", go_float(d.as_secs_f64()), c["sec"].as_str().unwrap().to_string()),
            ("Abs", d.abs().0.to_string(), c["abs"].as_str().unwrap().to_string()),
        ];
        for (m, want) in c["trunc"].as_object().unwrap() {
            got.push(("Truncate", d.truncate(SignedDuration(m.parse().unwrap())).0.to_string(), want.as_str().unwrap().to_string()));
        }
        for (m, want) in c["round"].as_object().unwrap() {
            got.push(("Round", d.round(SignedDuration(m.parse().unwrap())).0.to_string(), want.as_str().unwrap().to_string()));
        }
        for (what, g, w) in got {
            if g != w {
                bad.push(format!("Duration({}).{}: rust {} go {}", ns, what, g, w));
            }
        }
    }
    assert!(bad.is_empty(), "{} differ from Go:\n{}", bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn std_view_of_a_negative_duration_is_zero() {
    let d = parse_signed_duration("-5s").unwrap();
    assert!(d.is_negative());
    assert_eq!(d.to_std(), std::time::Duration::ZERO);
    assert!(!parse_signed_duration("5s").unwrap().is_negative());
    assert_eq!(parse_signed_duration("5s").unwrap().to_std(), std::time::Duration::from_secs(5));
    assert_eq!(SignedDuration::from(std::time::Duration::from_secs(u64::MAX)), SignedDuration::MAX);
    assert_eq!(SignedDuration::from(std::time::Duration::from_millis(1500)), SignedDuration(1_500_000_000));
}

#[test]
fn deadline_view_keeps_zero_and_turns_a_negative_value_into_one_nanosecond() {
    assert_eq!(SignedDuration::ZERO.to_std_deadline(), std::time::Duration::ZERO);
    assert_eq!(SignedDuration(7).to_std_deadline(), std::time::Duration::from_nanos(7));
    assert_eq!(SignedDuration(-7).to_std_deadline(), std::time::Duration::from_nanos(1));
}

#[test]
fn debug_and_display_print_like_go() {
    assert_eq!(format!("{}", SignedDuration(-1_500_000)), "-1.5ms");
    assert_eq!(format!("{:?}", SignedDuration(3_723_000_000_000)), "1h2m3s");
    assert_eq!(SignedDuration::MIN.abs(), SignedDuration::MAX);
}
