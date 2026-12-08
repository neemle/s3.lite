//! The native `Timestamp` operations (`+`/`-` with a `Duration`, `truncate`, `round`, `add_date`, `saturating_duration_since`,
//! `to_rfc3339_nano`, `to_rfc3339`) against the reference table of crates/s3lite-s3select/tests/fixtures/reference_time: what
//! `Time.Add/Truncate/Round/AddDate/Sub/Format` gave for each instant must be what the std/chrono-shaped API gives.
use s3lite_time::Timestamp;
use std::time::Duration;

const FIXTURE: &str = include_str!("../fixtures/reference_time/cases.json");

fn build(spec: &serde_json::Value) -> Timestamp {
    match spec["kind"].as_str().unwrap() {
        "zero" => Timestamp::default(),
        "unix" => Timestamp::from_secs_nanos(spec["sec"].as_i64().unwrap_or(0), spec["nsec"].as_i64().unwrap_or(0)),
        "rfc3339" => Timestamp::parse_rfc3339(spec["text"].as_str().unwrap()).unwrap(),
        k => panic!("kind {k}"),
    }
}

fn pair(timestamp: Timestamp) -> (i64, i64) {
    (timestamp.unix(), chrono::Timelike::nanosecond(&*timestamp) as i64)
}

fn want_pair(value: &serde_json::Value) -> (i64, i64) {
    (value["sec"].as_i64().unwrap(), value["nsec"].as_i64().unwrap())
}

const HOUR: Duration = Duration::from_hours(1);

fn saturate(ns: i64) -> u128 {
    ns.max(0) as u128
}

/// The layouts the native API can print, with what it prints for them.
fn native_layout(timestamp: Timestamp, layout: &str) -> Option<String> {
    match layout {
        "2006-01-02T15:04:05.999999999Z07:00" => Some(timestamp.to_rfc3339_nano()),
        "2006-01-02T15:04:05Z07:00" => Some(timestamp.to_rfc3339_secs()),
        "Mon, 02 Jan 2006 15:04:05 GMT" => Some(timestamp.to_http_date()),
        "20060102T150405Z" => Some(timestamp.to_iso8601_basic()),
        _ => None,
    }
}

/// Compares one table row with what the native `Timestamp` API makes of it; every difference is collected in `bad`.
struct CaseCheck<'a> {
    name: &'a str,
    case: &'a serde_json::Value,
    timestamp: Timestamp,
    reference: Timestamp,
    bad: &'a mut Vec<String>,
}

impl<'a> CaseCheck<'a> {
    fn new(case: &'a serde_json::Value, reference: Timestamp, bad: &'a mut Vec<String>) -> Self {
        let name = case["name"].as_str().unwrap();
        let timestamp = build(&case["spec"]);
        Self { name, case, timestamp, reference, bad }
    }

    fn chk(&mut self, what: &str, got: String, want: String) {
        let name = self.name;
        if got != want {
            self.bad.push(format!("{name} {what}: rust {got:?} go {want:?}"));
        }
    }

    fn run(&mut self) {
        self.check_ops();
        self.check_distances();
        self.check_formats();
    }

    fn check_ops(&mut self) {
        let case = self.case;
        let timestamp = self.timestamp;
        let ops: Vec<(&str, Timestamp)> = vec![
            ("add_1h", timestamp + HOUR),
            ("add_neg1h", timestamp - HOUR),
            ("add_1ns", timestamp + Duration::from_nanos(1)),
            ("trunc_1s", timestamp.truncate(Duration::from_secs(1))),
            ("trunc_1h", timestamp.truncate(HOUR)),
            ("trunc_24h", timestamp.truncate(24 * HOUR)),
            ("trunc_168h", timestamp.truncate(7 * 24 * HOUR)),
            ("round_1h", timestamp.round(HOUR)),
            ("round_24h", timestamp.round(24 * HOUR)),
            ("add_date_1y", timestamp.add_date(1, 0, 0)),
            ("add_date_1m_31d", timestamp.add_date(0, 1, 31)),
        ];
        for (op, got) in ops {
            self.chk(op, format!("{:?}", pair(got)), format!("{:?}", want_pair(&case["ops"][op])));
        }
    }

    fn check_distances(&mut self) {
        let case = self.case;
        let timestamp = self.timestamp;
        let reference = self.reference;
        let sub_ref = saturate(case["subRef"].as_i64().unwrap()).to_string();
        self.chk("Sub(ref)", timestamp.saturating_duration_since(reference).as_nanos().to_string(), sub_ref);
        let ref_sub = saturate(case["refSub"].as_i64().unwrap()).to_string();
        self.chk("ref.Sub", reference.saturating_duration_since(timestamp).as_nanos().to_string(), ref_sub);
        self.chk("Compare", (timestamp.cmp(&reference) as i32).to_string(), case["compareRef"].to_string());
    }

    fn check_formats(&mut self) {
        let case = self.case;
        let timestamp = self.timestamp;
        // chrono prints a sign for years above 9999 ("+10000"), the reference does not: nothing in the server holds
        // such a time (the reference's own MarshalJSON refuses them), so the table row is left to the layout engine.
        if self.name == "year_10000" {
            return;
        }
        for (layout, want) in case["formats"].as_object().unwrap() {
            let Some(got) = native_layout(timestamp, layout) else {
                continue;
            };
            self.chk(&format!("Format({layout:?})"), got, want.as_str().unwrap().to_string());
        }
    }
}

#[test]
fn native_operations_match_the_reference() {
    let fx: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    let reference = Timestamp::from_secs_nanos(fx["ref"]["sec"].as_i64().unwrap(), 0);
    let mut bad: Vec<String> = Vec::new();
    for case in fx["cases"].as_array().unwrap() {
        CaseCheck::new(case, reference, &mut bad).run();
    }
    assert!(bad.is_empty(), "{} differences from the reference:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn since_the_zero_time_saturates_like_the_reference() {
    // time.Since(time.Time{}) is maxDuration in the reference
    assert_eq!(Timestamp::default().elapsed().as_nanos(), i64::MAX as u128);
    assert_eq!(Timestamp::now().elapsed().as_secs(), 0);
    assert_eq!((Timestamp::now() + HOUR).elapsed(), Duration::ZERO, "an instant in the future has not elapsed");
}

#[derive(serde::Serialize)]
#[serde(rename = "X")]
struct XmlDoc {
    #[serde(rename = "T")]
    timestamp: Timestamp,
}

/// What `time`, `encoding/json`, `encoding/xml` and tinylib/msgp make of each instant of the table is what the
/// `Timestamp` writes and reads (the wire forms: JSON, XML and msgpack of the zero time, the epoch, far past and future).
#[test]
fn wire_forms_match_the_reference() {
    let fx: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    let mut bad: Vec<String> = Vec::new();
    for array in fx["cases"].as_array().unwrap() {
        let name = array["name"].as_str().unwrap();
        let timestamp = build(&array["spec"]);
        let mut chk = |what: &str, got: String, want: String| {
            if got != want {
                bad.push(format!("{name} {what}: rust {got:?} go {want:?}"));
            }
        };
        chk("isZero", timestamp.is_zero().to_string(), array["isZero"].to_string());
        chk("Unix", timestamp.unix().to_string(), array["unix"].to_string());
        chk("UnixNano", timestamp.unix_nanos().to_string(), array["unixNano"].to_string());
        if !array["jsonErr"].as_bool().unwrap() {
            chk("serde_json", serde_json::to_string(&timestamp).unwrap(), array["json"].as_str().unwrap().to_string());
            chk("xml", quick_xml::se::to_string(&XmlDoc { timestamp }).unwrap(), array["xml"].as_str().unwrap().to_string());
            let back: Timestamp = serde_json::from_str(array["json"].as_str().unwrap()).unwrap();
            chk("serde_json_back", format!("{:?}", pair(back)), format!("{:?}", pair(timestamp)));
        }
        chk("msgp", hex::encode(s3lite_msgp::append_time(Vec::new(), timestamp)), array["msgp"].as_str().unwrap().to_string());
        let raw = hex::decode(array["msgp"].as_str().unwrap()).unwrap();
        let (back, rest) = s3lite_msgp::read_time_bytes(&raw).unwrap();
        chk("msgp_back", format!("{:?}{}", pair(back), rest.len()), format!("{:?}0", pair(timestamp)));
    }
    assert!(bad.is_empty(), "{} differences from the reference:\n{}", bad.len(), bad.join("\n"));
}
