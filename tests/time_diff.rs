//! Go `time.Time` semantics (DOS-83, spec node "Go zero time semantics (DOS-83)").
//!
//! tests/fixtures/go_time/cases.json is produced by scripts/gen_go_time.sh (tests/fixtures/go_time/gen/main.go, run with the
//! Go toolchain of go-src): for a table of instants (Go's zero time, the Unix epoch, far past / future, nanoseconds, the
//! UnixNano overflow edge, time zones) it holds what Go's `time`, `encoding/json`, `encoding/xml` and tinylib/msgp make of
//! them. The Rust `Time` must give the same values, the same JSON / text / XML / msgp bytes and the same Format output.
//! Not compared: zone-preserving output of non-UTC times (the port's `Time` is a UTC instant; the table converts to UTC),
//! and `Sub` below zero (std durations are unsigned, the port saturates at 0).
use s3lite_api::vendor::msgp;
use s3lite_time::Timestamp;
use s3lite_api::vendor::time::{self as time, GoTime};

const FIXTURE: &str = include_str!("fixtures/go_time/cases.json");

fn fixture() -> serde_json::Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn build(spec: &serde_json::Value) -> Timestamp {
    match spec["kind"].as_str().unwrap() {
        "zero" => Timestamp::default(),
        "unix" => time::Unix(spec["sec"].as_i64().unwrap_or(0), spec["nsec"].as_i64().unwrap_or(0)),
        "rfc3339" => time::Parse(time::RFC3339Nano, spec["text"].as_str().unwrap()).unwrap(),
        k => panic!("kind {}", k),
    }
}

fn pair(t: Timestamp) -> (i64, i64) {
    (t.unix(), t.Nanosecond() as i64)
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
    let ref_t = time::Unix(fx["ref"]["sec"].as_i64().unwrap(), 0);
    let mut bad: Vec<String> = Vec::new();
    for c in fx["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let t = build(&c["spec"]);
        let mut chk = |what: &str, got: String, want: String| {
            if got != want {
                bad.push(format!("{} {}: rust {:?} go {:?}", name, what, got, want));
            }
        };
        chk("isZero", t.is_zero().to_string(), c["isZero"].to_string());
        chk("Unix", t.unix().to_string(), c["unix"].to_string());
        chk("UnixMilli", t.unix_millis().to_string(), c["unixMilli"].to_string());
        chk("UnixMicro", t.unix_micros().to_string(), c["unixMicro"].to_string());
        chk("UnixNano", t.unix_nanos().to_string(), c["unixNano"].to_string());
        match t.MarshalJSON() {
            Ok(b) => chk("json", String::from_utf8(b).unwrap(), c["json"].as_str().unwrap().to_string()),
            Err(_) => chk("jsonErr", "true".into(), c["jsonErr"].to_string()),
        }
        match t.MarshalText() {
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
        chk("String", t.String(), c["string"].as_str().unwrap().to_string());
        chk("msgp", hex::encode(msgp::AppendTime(Vec::new(), t)), c["msgp"].as_str().unwrap().to_string());
        let raw = hex::decode(c["msgp"].as_str().unwrap()).unwrap();
        let (back, rest) = msgp::ReadTimeBytes(&raw).unwrap();
        chk("msgp_back", format!("{:?}{}", pair(back), rest.len()), format!("{:?}0", pair(t)));
        for (layout, want) in c["formats"].as_object().unwrap() {
            chk(&format!("Format({:?})", layout), t.Format(layout), want.as_str().unwrap().to_string());
        }
        chk("Weekday", t.Weekday().to_string(), c["weekday"].to_string());
        chk("YearDay", t.YearDay().to_string(), c["yearDay"].to_string());
        let (y, m, d) = t.Date();
        chk("Date", format!("[{},{},{}]", y, m, d), c["date"].to_string().replace(' ', ""));
        let (h, mi, s) = t.Clock();
        chk("Clock", format!("[{},{},{}]", h, mi, s), c["clock"].to_string().replace(' ', ""));
        let ops: Vec<(&str, Timestamp)> = vec![
            ("add_1h", t.Add(time::Hour)),
            ("add_neg1h", t.Add(-3_600_000_000_000i64)),
            ("add_1ns", t.Add(time::Nanosecond)),
            ("trunc_1s", t.Truncate(time::Second)),
            ("trunc_1h", t.Truncate(time::Hour)),
            ("trunc_24h", t.Truncate(24 * time::Hour)),
            ("trunc_168h", t.Truncate(7 * 24 * time::Hour)),
            ("round_1h", t.Round(time::Hour)),
            ("round_24h", t.Round(24 * time::Hour)),
            ("add_date_1y", t.AddDate(1, 0, 0)),
            ("add_date_1m_31d", t.AddDate(0, 1, 31)),
        ];
        for (op, got) in ops {
            chk(op, format!("{:?}", pair(got)), format!("{:?}", want_pair(&c["ops"][op])));
        }
        let sat = |ns: i64| ns.max(0) as u128;
        chk("Sub(ref)", t.Sub(ref_t).as_nanos().to_string(), sat(c["subRef"].as_i64().unwrap()).to_string());
        chk("ref.Sub", ref_t.Sub(t).as_nanos().to_string(), sat(c["refSub"].as_i64().unwrap()).to_string());
        chk("Before", t.is_before(ref_t).to_string(), c["beforeRef"].to_string());
        chk("After", t.is_after(ref_t).to_string(), c["afterRef"].to_string());
        chk("Equal(Unix(0,0))", t.is_equal(time::Unix(0, 0)).to_string(), c["equalEpoch"].to_string());
        chk("Compare", t.Compare(ref_t).to_string(), c["compareRef"].to_string());
    }
    assert!(bad.is_empty(), "{} differences from Go:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn parse_matches_go() {
    let fx = fixture();
    let mut bad: Vec<String> = Vec::new();
    for p in fx["parses"].as_array().unwrap() {
        let (layout, value) = (p["layout"].as_str().unwrap(), p["value"].as_str().unwrap());
        let got = time::Parse(layout, value);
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
            (Err(e), true) => bad.push(format!("Parse({:?}, {:?}) fails ({}), Go parses", layout, value, e)),
        }
    }
    assert!(bad.is_empty(), "{} differences from Go:\n{}", bad.len(), bad.join("\n"));
}

// ---- semantics that do not need the Go table ----

#[test]
fn zero_and_epoch_are_different_instants() {
    let zero = Timestamp::default();
    let epoch = time::Unix(0, 0);
    assert!(zero.is_zero());
    assert!(!epoch.is_zero());
    assert_eq!(zero.unix(), -62135596800);
    assert_eq!(epoch.unix(), 0);
    assert_ne!(zero, epoch);
    assert!(zero.is_before(epoch));
    assert_eq!(zero.Format(time::RFC3339), "0001-01-01T00:00:00Z");
    assert_eq!(epoch.Format(time::RFC3339), "1970-01-01T00:00:00Z");
    assert_eq!(Timestamp::zero(), zero);
    assert_eq!(Timestamp::epoch(), epoch);
    assert!(Option::<Timestamp>::None.unwrap_or_default().is_zero());
    // the zero time is exactly what Go's msgp writes: ext 5, sec = -62135596800, nsec = 0
    assert_eq!(hex::encode(msgp::AppendTime(Vec::new(), zero)), "c70c05fffffff1886e090000000000");
    assert_eq!(hex::encode(msgp::AppendGoTime(Vec::new(), epoch)), "c70c05000000000000000000000000");
}

#[test]
fn since_zero_saturates_like_go() {
    // time.Since(time.Time{}) is maxDuration in Go
    assert_eq!(time::Since(Timestamp::default()).as_nanos(), i64::MAX as u128);
}

// ---- structs that derive Default carry Go's zero time, not the Unix epoch ----

const GO_ZERO_MSGP: &str = "c70c05fffffff1886e090000000000";
const EPOCH_MSGP: &str = "c70c05000000000000000000000000";
const GO_ZERO_JSON: &str = "0001-01-01T00:00:00Z";

fn json_times(v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(m) => m.iter().for_each(|(k, x)| match x {
            serde_json::Value::String(s) if s.len() >= 20 && s.as_bytes()[4] == b'-' && s.as_bytes()[10] == b'T' => out.push((k.clone(), s.clone())),
            _ => json_times(x, out),
        }),
        serde_json::Value::Array(a) => a.iter().for_each(|x| json_times(x, out)),
        _ => {}
    }
}

#[test]
fn default_object_info_and_file_info_are_go_zero() {
    use s3lite_types::cmd::{FileInfo, ObjectInfo};
    let oi = ObjectInfo::default();
    assert!(oi.ModTime.is_zero() && oi.SuccessorModTime.is_zero() && oi.RestoreExpires.is_zero() && oi.Expires.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&oi).unwrap(), &mut times);
    assert!(!times.is_empty());
    for (k, v) in &times {
        assert_eq!(v, GO_ZERO_JSON, "ObjectInfo.{}", k);
    }
    let fi = FileInfo::default();
    assert!(fi.ModTime.is_zero() && fi.SuccessorModTime.is_zero());
    let b = hex::encode(fi.MarshalMsg(Vec::new()).unwrap());
    assert!(b.contains(GO_ZERO_MSGP) && !b.contains(EPOCH_MSGP), "FileInfo zero msgp: {}", b);
    // a FileInfo that really is at the epoch keeps it
    let mut e = FileInfo::default();
    e.ModTime = time::Unix(0, 0);
    let b = hex::encode(e.MarshalMsg(Vec::new()).unwrap());
    assert!(b.contains(EPOCH_MSGP), "{}", b);
    let mut back = FileInfo::default();
    back.UnmarshalMsg(&hex::decode(&b).unwrap()).unwrap();
    assert!(!back.ModTime.is_zero());
    assert_eq!(back.ModTime.unix(), 0);
}

#[test]
fn default_credentials_and_rebalance_info_are_go_zero() {
    use s3lite_api::cmd::rebalanceInfo;
    use s3lite_api::domain::auth::auth::Credentials;
    let c = Credentials::default();
    assert!(c.Expiration.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&c).unwrap(), &mut times);
    assert_eq!(times, vec![("expiration".to_string(), GO_ZERO_JSON.to_string())]);
    let r = rebalanceInfo::default();
    assert!(r.StartTime.is_zero() && r.EndTime.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&r).unwrap(), &mut times);
    assert_eq!(times.len(), 2);
    assert!(times.iter().all(|(_, v)| v == GO_ZERO_JSON));
    let b = hex::encode(r.MarshalMsg(Vec::new()).unwrap());
    assert_eq!(b.matches(GO_ZERO_MSGP).count(), 2, "{}", b);
}
