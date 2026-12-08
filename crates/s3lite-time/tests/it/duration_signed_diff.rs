//! The signed `time.Duration` of the port (s3lite_time::SignedDuration) against the real `time` package (DOS-83).
//! crates/s3lite-time/tests/fixtures/reference_duration/cases.json is produced by the generator (tests/fixtures/reference_duration/gen/):
//! what time.ParseDuration makes of ~470 strings (negative values, signs, fractions, every unit, the int64 overflow edges and the
//! error texts) and what String / Seconds / Minutes / Hours / Milliseconds / Microseconds / Abs / Truncate / Round give for a
//! table of int64 nanosecond counts. Every line must be identical.
use serde_json::Value;
use s3lite_time::{parse_signed_duration, SignedDuration};

const FIXTURE: &str = include_str!("../fixtures/reference_duration/cases.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

// the IEEE bits in hex, like the reference driver prints them
fn wire_float(x: f64) -> String {
    format!("{:x}", x.to_bits())
}

#[test]
fn parse_duration_matches_reference_including_negative_values() {
    let fx = fixture();
    let cases = fx["parse"].as_array().unwrap();
    assert!(cases.len() > 400);
    let mut bad = Vec::new();
    let mut negatives = 0;
    for case in cases {
        let input = case["in"].as_str().unwrap();
        let got = parse_signed_duration(input);
        if case["ok"].as_bool().unwrap() {
            let want: i64 = case["ns"].as_str().unwrap().parse().unwrap();
            negatives += (want < 0) as usize;
            match got {
                Ok(data) if data.as_nanos() == want && data.to_string() == case["str"].as_str().unwrap() => {}
                other => bad.push(format!("{:?}: go {} ({}) rust {:?}", input, want, case["str"], other.map(|data| (data.0, data.to_string())))),
            }
        } else {
            match got {
                Err(error) if error.to_string() == case["err"].as_str().unwrap() => {}
                other => bad.push(format!("{:?}: go error {:?} rust {:?}", input, case["err"], other.map(|data| data.0).map_err(|error| error.to_string()))),
            }
        }
    }
    assert!(negatives > 50, "the table holds negative durations");
    assert!(bad.is_empty(), "{} of {} differ from the reference:\n{}", bad.len(), cases.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn duration_methods_match_the_reference() {
    let fx = fixture();
    let mut bad = Vec::new();
    for array in fx["ops"].as_array().unwrap() {
        let ns: i64 = array["ns"].as_str().unwrap().parse().unwrap();
        let signed_duration = SignedDuration(ns);
        let mut got = vec![
            ("String", signed_duration.to_string(), array["str"].as_str().unwrap().to_string()),
            ("Seconds", wire_float(signed_duration.as_secs_f64()), array["sec"].as_str().unwrap().to_string()),
            ("Abs", signed_duration.abs().0.to_string(), array["abs"].as_str().unwrap().to_string()),
        ];
        for (message, want) in array["trunc"].as_object().unwrap() {
            got.push(("Truncate", signed_duration.truncate(SignedDuration(message.parse().unwrap())).0.to_string(), want.as_str().unwrap().to_string()));
        }
        for (message, want) in array["round"].as_object().unwrap() {
            got.push(("Round", signed_duration.round(SignedDuration(message.parse().unwrap())).0.to_string(), want.as_str().unwrap().to_string()));
        }
        for (what, value, w) in got {
            if value != w {
                bad.push(format!("Duration({}).{}: rust {} go {}", ns, what, value, w));
            }
        }
    }
    assert!(bad.is_empty(), "{} differ from the reference:\n{}", bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn std_view_of_a_negative_duration_is_zero() {
    let signed_duration = parse_signed_duration("-5s").unwrap();
    assert!(signed_duration.is_negative());
    assert_eq!(signed_duration.to_std(), std::time::Duration::ZERO);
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
fn debug_and_display_print_like_the_reference() {
    assert_eq!(format!("{}", SignedDuration(-1_500_000)), "-1.5ms");
    assert_eq!(format!("{:?}", SignedDuration(3_723_000_000_000)), "1h2m3s");
    assert_eq!(SignedDuration::MIN.abs(), SignedDuration::MAX);
}
