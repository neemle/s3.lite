//! Go `time.Time` semantics (DOS-83, spec node "Go zero time semantics (DOS-83)").
//!
//! crates/s3lite-s3select/tests/fixtures/go_time/cases.json is produced by scripts/gen_go_time.sh (crates/s3lite-s3select/tests/fixtures/go_time/gen/main.go, run with the
//! Go toolchain of go-src): for a table of instants (Go's zero time, the Unix epoch, far past / future, nanoseconds, the
//! UnixNano overflow edge, time zones) it holds what Go's `time`, `encoding/json`, `encoding/xml` and tinylib/msgp make of
//! them. The Rust `Time` must give the same values, the same JSON / text / XML / msgp bytes and the same Format output.
//! Not compared: zone-preserving output of non-UTC times (the port's `Time` is a UTC instant; the table converts to UTC),
//! and `Sub` below zero (std durations are unsigned, the port saturates at 0).
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use s3lite_s3select::vendor::time::{self as time, GoTime};

const FIXTURE: &str = include_str!("../fixtures/go_time/cases.json");

fn fixture() -> serde_json::Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn build(spec: &serde_json::Value) -> Timestamp {
    match spec["kind"].as_str().unwrap() {
        "zero" => Timestamp::default(),
        "unix" => time::unix(spec["sec"].as_i64().unwrap_or(0), spec["nsec"].as_i64().unwrap_or(0)),
        "rfc3339" => time::parse_text(time::RFC3339_NANO, spec["text"].as_str().unwrap()).unwrap(),
        k => panic!("kind {k}"),
    }
}

fn pair(t: Timestamp) -> (i64, i64) {
    (t.unix(), t.nanosecond_of_second() as i64)
}

fn want_pair(v: &serde_json::Value) -> (i64, i64) {
    (v["sec"].as_i64().unwrap(), v["nsec"].as_i64().unwrap())
}

#[derive(serde::Serialize)]
#[serde(rename = "X")]
struct XmlDoc {
    #[serde(rename = "T")]
    t: Timestamp,
}

#[test]
fn table_matches_go() {
    let fx = fixture();
    let ref_t = time::unix(fx["ref"]["sec"].as_i64().unwrap(), 0);
    let mut bad: Vec<String> = Vec::new();
    for c in fx["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let t = build(&c["spec"]);
        let mut chk = |what: &str, got: String, want: String| {
            if got != want {
                bad.push(format!("{name} {what}: rust {got:?} go {want:?}"));
            }
        };
        chk("isZero", t.is_zero().to_string(), c["isZero"].to_string());
        chk("Unix", t.unix().to_string(), c["unix"].to_string());
        chk("UnixMilli", t.unix_millis().to_string(), c["unixMilli"].to_string());
        chk("UnixMicro", t.unix_micros().to_string(), c["unixMicro"].to_string());
        chk("UnixNano", t.unix_nanos().to_string(), c["unixNano"].to_string());
        match t.marshal_json() {
            Ok(b) => chk("json", String::from_utf8(b).unwrap(), c["json"].as_str().unwrap().to_string()),
            Err(_) => chk("jsonErr", "true".into(), c["jsonErr"].to_string()),
        }
        match t.marshal_text() {
            Ok(b) => chk("text", String::from_utf8(b).unwrap(), c["text"].as_str().unwrap().to_string()),
            Err(_) => chk("textErr", "true".into(), c["textErr"].to_string()),
        }
        if !c["jsonErr"].as_bool().unwrap() {
            // serde (what the structs use) writes Go's json.Marshal spelling too
            chk("serde_json", serde_json::to_string(&t).unwrap(), c["json"].as_str().unwrap().to_string());
            chk("xml", quick_xml::se::to_string(&XmlDoc { t }).unwrap(), c["xml"].as_str().unwrap().to_string());
            let back: Timestamp = serde_json::from_str(c["json"].as_str().unwrap()).unwrap();
            chk("serde_json_back", format!("{:?}", pair(back)), format!("{:?}", pair(t)));
        }
        chk("String", t.string(), c["string"].as_str().unwrap().to_string());
        chk("msgp", hex::encode(msgp::append_time(Vec::new(), t)), c["msgp"].as_str().unwrap().to_string());
        let raw = hex::decode(c["msgp"].as_str().unwrap()).unwrap();
        let (back, rest) = msgp::read_time_bytes(&raw).unwrap();
        chk("msgp_back", format!("{:?}{}", pair(back), rest.len()), format!("{:?}0", pair(t)));
        for (layout, want) in c["formats"].as_object().unwrap() {
            chk(&format!("Format({layout:?})"), t.format(layout), want.as_str().unwrap().to_string());
        }
        chk("Weekday", t.day_of_week().to_string(), c["weekday"].to_string());
        chk("YearDay", t.year_day().to_string(), c["yearDay"].to_string());
        let (y, m, d) = t.date();
        chk("Date", format!("[{y},{m},{d}]"), c["date"].to_string().replace(' ', ""));
        let (h, mi, s) = t.clock();
        chk("Clock", format!("[{h},{mi},{s}]"), c["clock"].to_string().replace(' ', ""));
        let ops: Vec<(&str, Timestamp)> = vec![
            ("add_1h", t.add_entry(time::HOUR)),
            ("add_neg1h", t.add_entry(-3_600_000_000_000i64)),
            ("add_1ns", t.add_entry(time::NANOSECOND)),
            ("trunc_1s", t.truncate_to(time::SECOND)),
            ("trunc_1h", t.truncate_to(time::HOUR)),
            ("trunc_24h", t.truncate_to(24 * time::HOUR)),
            ("trunc_168h", t.truncate_to(7 * 24 * time::HOUR)),
            ("round_1h", t.round_to_multiple(time::HOUR)),
            ("round_24h", t.round_to_multiple(24 * time::HOUR)),
            ("add_date_1y", t.add_calendar_date(1, 0, 0)),
            ("add_date_1m_31d", t.add_calendar_date(0, 1, 31)),
        ];
        for (op, got) in ops {
            chk(op, format!("{:?}", pair(got)), format!("{:?}", want_pair(&c["ops"][op])));
        }
        let sat = |ns: i64| ns.max(0) as u128;
        chk("Sub(ref)", t.duration_since(ref_t).as_nanos().to_string(), sat(c["subRef"].as_i64().unwrap()).to_string());
        chk("ref.Sub", ref_t.duration_since(t).as_nanos().to_string(), sat(c["refSub"].as_i64().unwrap()).to_string());
        chk("Before", t.is_before(ref_t).to_string(), c["beforeRef"].to_string());
        chk("After", t.is_after(ref_t).to_string(), c["afterRef"].to_string());
        chk("Equal(Unix(0,0))", t.is_equal(time::unix(0, 0)).to_string(), c["equalEpoch"].to_string());
        chk("Compare", t.compare(ref_t).to_string(), c["compareRef"].to_string());
    }
    assert!(bad.is_empty(), "{} differences from Go:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn parse_matches_go() {
    let fx = fixture();
    let mut bad: Vec<String> = Vec::new();
    for p in fx["parses"].as_array().unwrap() {
        let (layout, value) = (p["layout"].as_str().unwrap(), p["value"].as_str().unwrap());
        let got = time::parse_text(layout, value);
        let ok = p["ok"].as_bool().unwrap();
        match (got, ok) {
            (Ok(t), true) => {
                let want = (p["sec"].as_i64().unwrap(), p["nsec"].as_i64().unwrap());
                if pair(t) != want || t.is_zero() != p["isZero"].as_bool().unwrap() {
                    bad.push(format!("Parse({:?}, {:?}) = {:?} zero={} go {:?} zero={}", layout, value, pair(t), t.is_zero(), want, p["isZero"]));
                }
            }
            (Err(_), false) => {}
            (Ok(t), false) => bad.push(format!("Parse({:?}, {:?}) = {:?}, Go errors", layout, value, pair(t))),
            (Err(e), true) => bad.push(format!("Parse({layout:?}, {value:?}) fails ({e}), Go parses")),
        }
    }
    assert!(bad.is_empty(), "{} differences from Go:\n{}", bad.len(), bad.join("\n"));
}

// ---- semantics that do not need the Go table ----

#[test]
fn zero_and_epoch_are_different_instants() {
    let zero = Timestamp::default();
    let epoch = time::unix(0, 0);
    assert!(zero.is_zero());
    assert!(!epoch.is_zero());
    assert_eq!(zero.unix(), -62135596800);
    assert_eq!(epoch.unix(), 0);
    assert_ne!(zero, epoch);
    assert!(zero.is_before(epoch));
    assert_eq!(zero.format(time::RFC3339), "0001-01-01T00:00:00Z");
    assert_eq!(epoch.format(time::RFC3339), "1970-01-01T00:00:00Z");
    assert_eq!(Timestamp::zero(), zero);
    assert_eq!(Timestamp::epoch(), epoch);
    assert!(Option::<Timestamp>::None.unwrap_or_default().is_zero());
    // the zero time is exactly what Go's msgp writes: ext 5, sec = -62135596800, nsec = 0
    assert_eq!(hex::encode(msgp::append_time(Vec::new(), zero)), "c70c05fffffff1886e090000000000");
    assert_eq!(hex::encode(msgp::append_go_time(Vec::new(), epoch)), "c70c05000000000000000000000000");
}

#[test]
fn since_zero_saturates_like_go() {
    // time.Since(time.Time{}) is maxDuration in Go
    assert_eq!(time::since(Timestamp::default()).as_nanos(), i64::MAX as u128);
}
