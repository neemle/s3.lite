//! Panic paths and error paths of the scanner message decoders: truncated or corrupt msgp must return errors, never
//! panic (the grid feeds these decoders with bytes from the network).
use super::common::{cache, entry, unhex};
use s3lite_rpc_proto::cmd::{NsScannerOptions, NsScannerResp};
use s3lite_testkit::catch_panic;

type Opts = NsScannerOptions;
type Resp = NsScannerResp;

fn valid_options() -> Vec<u8> {
    let ns_scanner_options: Opts = NsScannerOptions { disk_id: "disk".into(), scan_mode: 2, cache: Some(Box::new(cache("seven"))) };
    ns_scanner_options.marshal_msg(Vec::new()).unwrap()
}

fn valid_response() -> Vec<u8> {
    let ns_scanner_resp: Resp = NsScannerResp { update: Some(Box::new(entry(1))), final_: Some(Box::new(cache("two"))) };
    ns_scanner_resp.marshal_msg(Vec::new()).unwrap()
}

fn decode_options(bytes: &[u8]) -> Result<(), String> {
    catch_panic(|| Opts::default().unmarshal_msg(bytes).map(|_| ())).expect("decoder must not panic").map_err(|error| error.to_string())
}

fn decode_response(bytes: &[u8]) -> Result<(), String> {
    catch_panic(|| Resp::default().unmarshal_msg(bytes).map(|_| ())).expect("decoder must not panic").map_err(|error| error.to_string())
}

#[test]
fn every_truncation_of_an_options_message_is_an_error() {
    let test_valid_options = valid_options();
    for n in 0..test_valid_options.len() {
        assert!(decode_options(&test_valid_options[..n]).is_err(), "prefix of {n} bytes decoded");
    }
    assert!(decode_options(&test_valid_options).is_ok());
}

#[test]
fn every_truncation_of_a_response_message_is_an_error() {
    let test_valid_response = valid_response();
    for n in 0..test_valid_response.len() {
        assert!(decode_response(&test_valid_response[..n]).is_err(), "prefix of {n} bytes decoded");
    }
    assert!(decode_response(&test_valid_response).is_ok());
}

#[test]
fn wrong_field_types_name_the_field() {
    // "id" holds an int, "m" holds a string, "c" holds a string where the nested map belongs.
    for (hex, field) in [("81a26964 01", "DiskID"), ("81a16d a161", "ScanMode"), ("81a163 a161", "Cache")] {
        let error = decode_options(&unhex(&hex.replace(' ', ""))).expect_err(field);
        assert!(error.contains(field), "{error} lacks {field}");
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
    let mut test_unhex = unhex("81a27a7a");
    test_unhex.extend(std::iter::repeat_n(0x91, 500));
    test_unhex.push(0x01);
    assert!(decode_options(&test_unhex).is_ok());
    test_unhex.truncate(test_unhex.len() - 1);
    assert!(decode_options(&test_unhex).is_err());
}

#[test]
fn hostile_nesting_is_an_error_not_a_stack_overflow() {
    // 200k nested arrays used to abort the process (the old recursion limit was 100k frames)
    let mut test_unhex = unhex("81a27a7a");
    test_unhex.extend(std::iter::repeat_n(0x91, 200_000));
    test_unhex.push(0x01);
    assert!(decode_options(&test_unhex).is_err());
    assert!(decode_response(&test_unhex).is_err());
}

#[test]
fn random_bytes_never_panic() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..4000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let len = (x % 24) as usize;
        let garbage: Vec<u8> = (0..len).map(|i| (x >> ((i % 8) * 8)) as u8 ^ (i as u8).wrapping_mul(37)).collect();
        let _ = decode_options(&garbage);
        let _ = decode_response(&garbage);
    }
}

#[test]
fn mutated_valid_messages_never_panic() {
    for base in [valid_options(), valid_response()] {
        for i in 0..base.len() {
            for flip in [0x01u8, 0x80, 0xff] {
                let mut test_base = base.clone();
                test_base[i] ^= flip;
                let _ = decode_options(&test_base);
                let _ = decode_response(&test_base);
            }
        }
    }
}

#[test]
fn payload_decode_errors_are_wrapped_with_the_field() {
    let error = decode_response(&unhex("81a175a161")).unwrap_err();
    assert!(error.contains("Update"), "{error}");
    let error = decode_response(&unhex("81a166a161")).unwrap_err();
    assert!(error.contains("Final"), "{error}");
}
