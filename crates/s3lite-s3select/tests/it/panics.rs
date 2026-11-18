//! Malformed input must never panic: SQL parser, CSV, JSON, compressed streams and Parquet. Every case runs
//! under `catch_panic`; a panic (or the engine's own `GoPanic` conversion) fails the test with the input named.
use crate::contract::{CSV_IN, CSV_OBJECT, JSON_OUT};
use crate::support::{request, run, Outcome, CSV_OUT};
use s3lite_s3select::internal::s3select::sql;
use s3lite_testkit::catch_panic;

fn run_sync(object: &[u8], request: &str) -> Outcome {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(run(object, request))
}

fn assert_no_panic(label: &str, object: &[u8], request: &str) -> Outcome {
    match catch_panic(|| run_sync(object, request)) {
        Ok(o) => o,
        Err(message) => panic!("{label}: panicked: {message}"),
    }
}

/// xorshift64: a deterministic stream for the mutation tests.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mutate(source: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut v = source.to_vec();
    for _ in 0..1 + rng.next() % 4 {
        let at = (rng.next() as usize) % v.len().max(1);
        match rng.next() % 4 {
            0 if !v.is_empty() => v[at] = rng.next() as u8,
            1 if !v.is_empty() => {
                v.remove(at);
            }
            2 => v.insert(at.min(v.len()), rng.next() as u8),
            _ => v.truncate(at),
        }
    }
    v
}

const BAD_SQL: &[&str] = &[
    "", " ", ";", "select", "select *", "select * from", "select * from s3object where", "select ( from s3object",
    "select * from s3object where a = 'unterminated", "select * from s3object where a = \"unterminated",
    "select * from s3object limit -1", "select * from s3object limit 99999999999999999999999",
    "select cast(a as) from s3object", "select a from s3object s join s3object t", "select a b c d from s3object",
    "select * from s3object where a in ()", "select * from s3object where a between 1", "select \u{0} from s3object",
    "select \u{feff}* from s3object", "select * from s3object where a like 'x' escape ''",
    "select substring(a from 0 for -1) from s3object",
    "select * from s3object where a = 1e999999999", "select * from s3object where a = 99999999999999999999999999999999",
    "select date_add(year, 99999999999, a) from s3object", "select to_timestamp('x') from s3object",
    "select utcnow() - from s3object", "select * from s3object[*].a[*][*]", "select s._1._2._3 from s3object s",
];

#[test]
fn the_sql_parser_rejects_garbage_without_panicking() {
    for q in BAD_SQL {
        let r = catch_panic(|| sql::parse_select_statement(q).is_ok());
        assert!(r.is_ok(), "{q:?} panicked: {:?}", r.err());
    }
}

fn parse_error(q: &str) -> Option<(String, String)> {
    let e = sql::parse_select_statement(q).err()?;
    let s = s3lite_errkit::find::<_, sql::S3Error>(&e)?;
    Some((s.error_code(), s.error_message()))
}

#[test]
fn nesting_at_the_limit_parses_and_beyond_it_is_a_clean_error() {
    let ok = format!("select * from s3object where {}1=1{}", "(".repeat(30), ")".repeat(30));
    assert_eq!(parse_error(&ok), None);
    for depth in [33usize, 100, 5000] {
        let q = format!("select * from s3object where {}1=1{}", "(".repeat(depth), ")".repeat(depth));
        let (code, message) = parse_error(&q).unwrap_or_else(|| panic!("depth {depth} must be rejected"));
        assert_eq!(code, "ParseSelectFailure");
        assert!(message.contains("nested too deeply"), "{message}");
        let f = format!("select {}1{} from s3object", "coalesce(".repeat(depth), ")".repeat(depth));
        assert!(parse_error(&f).is_some(), "function nesting {depth}");
    }
}

#[test]
fn long_not_chains_are_bounded_too() {
    let q = |n: usize| format!("select * from s3object where {}a = 1", "not ".repeat(n));
    assert_eq!(parse_error(&q(150)), None);
    let (_, message) = parse_error(&q(250)).expect("250 NOTs are rejected");
    assert!(message.contains("nested too deeply"), "{message}");
}

#[test]
fn a_query_at_the_nesting_limit_evaluates_without_overflowing_the_stack() {
    let sql = format!("select s.id from s3object s where {}s.id = '2'{}", "(".repeat(30), ")".repeat(30));
    let o = assert_no_panic("deep but legal", CSV_OBJECT.as_bytes(), &request(&sql, CSV_IN, CSV_OUT));
    assert_eq!(o.records, "2
");
}

#[test]
fn mutated_sql_never_panics() {
    let seed = "select s.a, count(*) from s3object s where s.b like 'x%' and cast(s.c as int) between 1 and 9 limit 5";
    let mut rng = Rng(0x9e3779b97f4a7c15);
    for i in 0..400 {
        let q = String::from_utf8_lossy(&mutate(seed.as_bytes(), &mut rng)).to_string();
        assert!(catch_panic(|| sql::parse_select_statement(&q).is_ok()).is_ok(), "mutation {i}: {q:?}");
    }
}

#[test]
fn malformed_csv_objects_end_in_a_message_not_a_panic() {
    let cases: [(&str, &[u8]); 8] = [
        ("unterminated quote", b"a,b\n\"x,1\n2,3\n"),
        ("bare cr", b"a,b\r1,2\r3,4"),
        ("nul bytes", b"a,b\n\x001,\x002\n"),
        ("invalid utf8", b"a,b\n\xff\xfe,\xc3\x28\n"),
        ("ragged rows", b"a,b,c\n1\n1,2,3,4,5\n\n,\n"),
        ("header only", b"a,b,c"),
        ("empty object", b""),
        ("quote in the middle", b"a,b\nx\"y,z\"w\n"),
    ];
    for (label, object) in cases {
        // an object without a data row after the header is rejected by `Open` (EOF); everything else streams
        assert_no_panic(label, object, &request("select * from s3object", CSV_IN, CSV_OUT));
    }
}

#[test]
fn an_oversized_csv_record_is_an_error_event() {
    let mut object = b"a,b\n".to_vec();
    object.extend(std::iter::repeat_n(b'x', 2 << 20));
    object.extend_from_slice(b",1\n");
    let o = assert_no_panic("2 MiB field", &object, &request("select * from s3object", CSV_IN, CSV_OUT));
    assert!(o.stream_error.is_some() || o.request_error.is_some(), "{:?}", o.messages);
}

#[test]
fn malformed_json_objects_end_in_a_message_not_a_panic() {
    let deep = format!("{}1{}", "[".repeat(2000), "]".repeat(2000));
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("truncated", b"{\"a\":".to_vec()),
        ("lone surrogate", b"{\"a\":\"\\ud800\"}\n".to_vec()),
        ("bad escape", b"{\"a\":\"\\q\"}\n".to_vec()),
        ("trailing garbage", b"{\"a\":1} xx\n{\"a\":2}\n".to_vec()),
        ("huge number", b"{\"a\":1e999999}\n{\"a\":-0}\n{\"a\":123456789012345678901234567890}\n".to_vec()),
        ("deep nesting", deep.into_bytes()),
        ("invalid utf8", b"{\"a\":\"\xff\xfe\"}\n".to_vec()),
        ("only whitespace", b" \n\t\n".to_vec()),
    ];
    for (label, object) in cases {
        for ty in ["LINES", "DOCUMENT"] {
            let inp = format!("<JSON><Type>{ty}</Type></JSON>");
            assert_no_panic(label, &object, &request("select * from s3object s", &inp, JSON_OUT));
        }
    }
}

#[test]
fn damaged_compressed_streams_end_in_a_message_not_a_panic() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(CSV_OBJECT.as_bytes()).unwrap();
    let good = gz.finish().unwrap();
    let mut rng = Rng(42);
    for ct in ["GZIP", "BZIP2", "ZSTD", "LZ4", "SNAPPY", "S2"] {
        let inp = format!("<CompressionType>{ct}</CompressionType><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>");
        let req = request("select * from s3object", &inp, CSV_OUT);
        assert_no_panic(&format!("{ct} empty"), b"", &req);
        assert_no_panic(&format!("{ct} gzip bytes"), &good, &req);
        for i in 0..60 {
            assert_no_panic(&format!("{ct} mutation {i}"), &mutate(&good, &mut rng), &req);
        }
    }
}

#[test]
fn mutated_csv_and_json_objects_never_panic() {
    let mut rng = Rng(7);
    let csv_req = request("select s.name, s.score from s3object s where s.id != '2'", CSV_IN, JSON_OUT);
    let json = b"{\"a\":{\"b\":[1,2,{\"c\":null}]},\"k\":\"v\\u00e9\"}\n{\"a\":1.5e3,\"k\":true}\n";
    let json_req = request("select s.k, s.a.b[0] from s3object s", "<JSON><Type>LINES</Type></JSON>", CSV_OUT);
    for i in 0..150 {
        assert_no_panic(&format!("csv {i}"), &mutate(CSV_OBJECT.as_bytes(), &mut rng), &csv_req);
        assert_no_panic(&format!("json {i}"), &mutate(json, &mut rng), &json_req);
    }
}

#[test]
fn a_parquet_request_without_the_server_switch_is_rejected() {
    let q = request("select * from s3object", "<Parquet/>", CSV_OUT);
    let o = assert_no_panic("parquet off", b"PAR1garbagePAR1", &q);
    assert!(o.request_error.is_some(), "{o:?}");
}
