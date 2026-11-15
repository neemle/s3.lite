//! Panic paths and error paths of the scanner message decoders: truncated or corrupt msgp must return errors, never
//! panic (the grid feeds these decoders with bytes from the network).
use super::common::{unhex, Payload};
use s3lite_rpc_proto::cmd::{nsScannerOptions, nsScannerResp};
use s3lite_rpc_proto::UsageMsgp;
use s3lite_testkit::catch_panic;

type Opts = nsScannerOptions<Payload>;
type Resp = nsScannerResp<Payload, Payload>;

fn valid_options() -> Vec<u8> {
    let o: Opts = nsScannerOptions { DiskID: "disk".into(), ScanMode: 2, Cache: Some(Box::new(Payload { n: 7 })) };
    o.MarshalMsg(Vec::new()).unwrap()
}

fn valid_response() -> Vec<u8> {
    let r: Resp = nsScannerResp { Update: Some(Box::new(Payload { n: 1 })), Final: Some(Box::new(Payload { n: 2 })) };
    r.MarshalMsg(Vec::new()).unwrap()
}

fn decode_options(b: &[u8]) -> Result<(), String> {
    catch_panic(|| Opts::default().UnmarshalMsg(b).map(|_| ())).expect("decoder must not panic").map_err(|e| e.to_string())
}

fn decode_response(b: &[u8]) -> Result<(), String> {
    catch_panic(|| Resp::default().UnmarshalMsg(b).map(|_| ())).expect("decoder must not panic").map_err(|e| e.to_string())
}

#[test]
fn every_truncation_of_an_options_message_is_an_error() {
    let b = valid_options();
    for n in 0..b.len() {
        assert!(decode_options(&b[..n]).is_err(), "prefix of {n} bytes decoded");
    }
    assert!(decode_options(&b).is_ok());
}

#[test]
fn every_truncation_of_a_response_message_is_an_error() {
    let b = valid_response();
    for n in 0..b.len() {
        assert!(decode_response(&b[..n]).is_err(), "prefix of {n} bytes decoded");
    }
    assert!(decode_response(&b).is_ok());
}

#[test]
fn wrong_field_types_name_the_field() {
    // "id" holds an int, "m" holds a string, "c" holds a string where the nested map belongs.
    for (hex, field) in [("81a26964 01", "DiskID"), ("81a16d a161", "ScanMode"), ("81a163 a161", "Cache")] {
        let err = decode_options(&unhex(&hex.replace(' ', ""))).expect_err(field);
        assert!(err.contains(field), "{err} lacks {field}");
    }
}

#[test]
fn not_a_map_is_an_error() {
    for hex in ["c0", "a161", "01", "90", "c4"] {
        assert!(decode_options(&unhex(hex)).is_err(), "{hex}");
        assert!(decode_response(&unhex(hex)).is_err(), "{hex}");
    }
}

#[test]
fn huge_declared_sizes_do_not_allocate_or_panic() {
    // map32 with 4 billion entries and no body; an unknown key holding an array32 / bin32 / str32 of that size.
    for hex in ["dfffffffff", "81a27a7add ffffffff", "81a27a7ac6ffffffff", "81a27a7adbffffffff"] {
        assert!(decode_options(&unhex(&hex.replace(' ', ""))).is_err(), "{hex}");
    }
}

#[test]
fn deeply_nested_unknown_values_are_rejected_or_skipped() {
    // nesting within the Skip limit (1000) is skipped; truncation is an error
    let mut b = unhex("81a27a7a");
    b.extend(std::iter::repeat(0x91).take(500));
    b.push(0x01);
    assert!(decode_options(&b).is_ok());
    b.truncate(b.len() - 1);
    assert!(decode_options(&b).is_err());
}

#[test]
fn hostile_nesting_is_an_error_not_a_stack_overflow() {
    // 200k nested arrays used to abort the process (the old recursion limit was 100k frames)
    let mut b = unhex("81a27a7a");
    b.extend(std::iter::repeat(0x91).take(200_000));
    b.push(0x01);
    assert!(decode_options(&b).is_err());
    assert!(decode_response(&b).is_err());
}

#[test]
fn random_bytes_never_panic() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..4000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let len = (x % 24) as usize;
        let b: Vec<u8> = (0..len).map(|i| (x >> ((i % 8) * 8)) as u8 ^ (i as u8).wrapping_mul(37)).collect();
        let _ = decode_options(&b);
        let _ = decode_response(&b);
    }
}

#[test]
fn mutated_valid_messages_never_panic() {
    for base in [valid_options(), valid_response()] {
        for i in 0..base.len() {
            for flip in [0x01u8, 0x80, 0xff] {
                let mut b = base.clone();
                b[i] ^= flip;
                let _ = decode_options(&b);
                let _ = decode_response(&b);
            }
        }
    }
}

#[derive(Clone, Default)]
struct Exploding;

impl UsageMsgp for Exploding {
    fn MarshalMsg(&self, _: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        panic!("marshal exploded")
    }
    fn UnmarshalMsg<'a>(&mut self, _: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        panic!("unmarshal exploded")
    }
}

#[test]
fn a_panicking_payload_codec_unwinds_to_the_caller() {
    // Documented in the crate docs: the messages call the payload codec directly and do not catch its panics.
    let m: nsScannerOptions<Exploding> = nsScannerOptions { DiskID: String::new(), ScanMode: 0, Cache: Some(Box::new(Exploding)) };
    assert_eq!(catch_panic(|| m.MarshalMsg(Vec::new())).map(|_| ()), Err("marshal exploded".to_string()));
    let b = unhex("81a163 81a16b01".replace(' ', "").as_str());
    let got = catch_panic(|| nsScannerOptions::<Exploding>::default().UnmarshalMsg(&b).map(|_| ()));
    assert_eq!(got.map(|_| ()), Err("unmarshal exploded".to_string()));
}

#[test]
fn payload_decode_errors_are_wrapped_with_the_field() {
    let err = decode_response(&unhex("81a175a161")).unwrap_err();
    assert!(err.contains("Update"), "{err}");
    let err = decode_response(&unhex("81a166a161")).unwrap_err();
    assert!(err.contains("Final"), "{err}");
}
