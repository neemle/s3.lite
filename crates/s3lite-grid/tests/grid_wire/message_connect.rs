use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use crate::constants::T_EXT;

pub(super) fn hx(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

pub(super) fn t0() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)
}

fn id16() -> [u8; 16] {
    let mut id = [0u8; 16];
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = i as u8;
    }
    id
}

// ---------------------------------------------------------------------------
// message (msgp:tuple, array of 7) - msg_gen.go:604-616
// ---------------------------------------------------------------------------

#[test]
fn message_connect_op_all_zero_fields() {
    // 0x97 array(7); MuxID 0, Seq 0, DeadlineMS 0, Handler 0 as fixints; Op 1 (OpConnect); Flags 0;
    // Payload nil -> msgp.AppendBytes(nil) is bin8 with length 0.
    let message = Message { op: OP_CONNECT, ..Default::default() };
    assert_eq!(hex(&message.marshal_msg(Vec::new()).unwrap()), "97000000000100c400");
    // msg_gen.go:683: 1 + Uint64Size + 2*Uint32Size + 3*Uint8Size + BytesPrefixSize + len(Payload)
    assert_eq!(message.msgsize(), 1 + 9 + 5 + 5 + 2 + 2 + 2 + 5);
}

#[test]
fn message_wide_fields_use_smallest_unsigned_width() {
    // MuxID 300 -> cd 012c; Seq 70000 -> ce 00011170; DeadlineMS 15000 -> cd 3a98; Handler 200 -> cc c8 (above 127);
    // Op 17 (OpMerged) -> fixint 11; Flags CRC|EOF = 3; Payload "hi" -> c4 02 6869.
    let message = Message { mux_id: 300, seq: 70000, deadline_ms: 15000, handler: HandlerID(200), op: OP_MERGED, flags: FLAG_CR_CXXH3 | FLAG_EOF, payload: Some(b"hi".to_vec()) };
    let want = "97 cd012c ce00011170 cd3a98 ccc8 11 03 c40268 69";
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));
    let mut back = Message::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.mux_id, back.seq, back.deadline_ms, back.handler, back.op, back.flags), (300, 70000, 15000, HandlerID(200), OP_MERGED, FLAG_CR_CXXH3 | FLAG_EOF));
    assert_eq!(back.payload.as_deref(), Some(&b"hi"[..]));
}

#[test]
fn message_mux_id_above_u32() {
    let message = Message { mux_id: 0x1_0000_0000, op: OP_REQUEST, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    // cf = uint64 marker
    assert_eq!(hex(&encoded), "97cf00000001000000000000000e00c400");
}

#[test]
fn message_decode_rejects_wrong_array_length_and_bad_payload() {
    // array(6): ArrayError{Wanted: 7, Got: 6} (msg_gen.go:626-629)
    let mut message = Message::default();
    assert!(message.unmarshal_msg(&hx("96 00 00 00 00 01 00")).is_err());
    // Payload of a type that is neither bin nor str
    assert!(message.unmarshal_msg(&hx("97 00 00 00 00 01 00 01")).is_err());
    // truncated
    assert!(message.unmarshal_msg(&hx("97 00 00")).is_err());
}

#[test]
fn message_parse_checks_the_xxh3_crc_trailer() {
    // connection.go queueMsg: marshal, then append the low 32 bits of xxh3-64 of the bytes as little endian.
    let message = Message { op: OP_REQUEST, mux_id: 7, seq: 1, handler: HandlerID(5), flags: FLAG_CR_CXXH3 | FLAG_EOF, payload: Some(b"abc".to_vec()), ..Default::default() };
    let mut encoded = message.marshal_msg(Vec::new()).unwrap();
    let hash32 = xxhash_rust::xxh3::xxh3_64(&encoded) as u32;
    encoded.extend_from_slice(&hash32.to_le_bytes());
    let mut got = Message::default();
    let (sub, rest) = got.parse(&encoded).unwrap();
    assert!(sub.is_none());
    assert!(rest.is_empty());
    assert_eq!((got.mux_id, got.op, got.handler), (7, OP_REQUEST, HandlerID(5)));
    assert_eq!(got.payload.as_deref(), Some(&b"abc"[..]));

    // flip a bit in the trailer
    let mut bad = encoded.clone();
    let n = bad.len();
    bad[n - 1] ^= 1;
    let mut got = Message::default();
    let error = got.parse(&bad).unwrap_err().to_string();
    assert!(error.contains("crc mismatch"), "{}", error);

    // CRC flag set but no trailer bytes at all
    let m2 = Message { op: OP_REQUEST, flags: FLAG_CR_CXXH3, ..Default::default() };
    let b2 = m2.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    assert!(got.parse(&b2).unwrap_err().to_string().contains("want crc len 4"));
}

#[test]
fn xxh3_known_answer_used_by_the_crc() {
    // XXH3-64("") = 0x2D06800538D394C2 (from the XXH3 reference vectors, also noted in the DOS-83 inventory).
    assert_eq!(xxhash_rust::xxh3::xxh3_64(b""), 0x2D06800538D394C2);
}

#[test]
fn message_parse_extracts_the_32_byte_subroute_before_the_crc() {
    // msg.go parse: subroute (32 bytes) is the last part of the header, before the CRC. The id is sha256(route) with
    // byte 0 replaced by the handler and byte 1 zeroed (types.go makeSubHandlerID).
    let sub = make_sub_handler_id(HandlerID(9), "pool/1");
    assert_eq!(sub.0[0], 9);
    assert_eq!(sub.0[1], 0);
    use sha2::{Digest, Sha256};
    let want = Sha256::digest(b"pool/1");
    assert_eq!(&sub.0[2..], &want[2..]);

    let message = Message { op: OP_REQUEST, mux_id: 3, handler: HandlerID(9), flags: FLAG_SUBROUTE | FLAG_CR_CXXH3, payload: Some(vec![1, 2, 3]), ..Default::default() };
    let mut encoded = message.marshal_msg(Vec::new()).unwrap();
    encoded.extend_from_slice(&sub.0);
    let hash32 = xxhash_rust::xxh3::xxh3_64(&encoded) as u32;
    encoded.extend_from_slice(&hash32.to_le_bytes());
    let mut got = Message::default();
    let (got_sub, rest) = got.parse(&encoded).unwrap();
    assert_eq!(got_sub, Some(sub));
    assert!(rest.is_empty());
}

#[test]
fn zero_length_payload_is_distinct_from_nil_via_flag() {
    // msg.go parse: an empty payload becomes nil unless FlagPayloadIsZero is set.
    let message = Message { op: OP_RESPONSE, payload: Some(vec![]), flags: FLAG_PAYLOAD_IS_ZERO, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    got.parse(&encoded).unwrap();
    assert_eq!(got.payload.as_deref(), Some(&[][..]));

    let message = Message { op: OP_RESPONSE, payload: None, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    got.parse(&encoded).unwrap();
    assert!(got.payload.is_none());
}

// ---------------------------------------------------------------------------
// connectReq / connectResp / muxConnectError / pingMsg / pongMsg - msg_gen.go
// ---------------------------------------------------------------------------

#[test]
fn connect_req_is_a_map_with_bin_id_and_ext5_time() {
    // msg_gen.go:265-281. Field order ID, Host, Time, Token; ID is msgp bin (not an array of ints).
    let request = ConnectReq { id: id16(), host: "http://h1:9000".to_string(), time: t0(), token: "tok".to_string() };
    let want = format!(
        "84 a249 44 c410 {} a448 6f7374 ae {} a454 696d65 {} a5546f6b656e a3 746f6b",
        hex(&id16()),
        hex(b"http://h1:9000"),
        T_EXT
    );
    let encoded = request.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));

    let mut back = ConnectReq::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.id, back.host.as_str(), back.time, back.token.as_str()), (id16(), "http://h1:9000", t0(), "tok"));
}

#[test]
fn connect_req_decoder_skips_unknown_keys_and_ignores_order() {
    // A newer peer may add keys; msgp skips them (msg_gen.go:325-330). Keys may come in any order.
    let mut bytes = hx("85");
    bytes.extend(hx("a5 546f6b656e a3 746f6b")); // Token
    bytes.extend(hx("a5 4578747261 93 01 02 03")); // Extra: [1,2,3]
    bytes.extend(hx("a4 486f7374 a2 6831")); // Host "h1"
    bytes.extend(hx("a2 4944 c410"));
    bytes.extend(id16()); // ID
    bytes.extend(hx("a4 54696d65"));
    bytes.extend(hx(T_EXT)); // Time
    let mut back = ConnectReq::default();
    let rest = back.unmarshal_msg(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.host.as_str(), back.token.as_str(), back.time, back.id), ("h1", "tok", t0(), id16()));
}

#[test]
fn connect_req_rejects_array_id_and_string_time() {
    // What the old serde stand-in wrote: ID as array of ints, Time as a string. Go refuses both.
    let mut invalid_bytes = hx("84 a2 4944 90"); // ID: empty array
    invalid_bytes.extend(hx("a4 486f7374 a0 a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(ConnectReq::default().unmarshal_msg(&invalid_bytes).is_err());
    // bin of the wrong length: msgp.ReadExactBytes -> ArrayError
    let mut invalid_bytes = hx("84 a2 4944 c408 0001020304050607 a4 486f7374 a0");
    invalid_bytes.extend(hx("a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(ConnectReq::default().unmarshal_msg(&invalid_bytes).is_err());
}

#[test]
fn connect_resp_accepted_and_rejected() {
    // msg_gen.go:427-440: "ID" bin(16), "Accepted" bool, "RejectedReason" str
    let ok = ConnectResp { id: id16(), accepted: true, rejected_reason: String::new() };
    let want = format!("83 a24944 c410 {} a8 4163636570746564 c3 ae 52656a6563746564526561736f6e a0", hex(&id16()));
    let encoded = ok.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));

    let rej = ConnectResp { id: id16(), accepted: false, rejected_reason: "auth token: boom".to_string() };
    let encoded = rej.marshal_msg(Vec::new()).unwrap();
    let mut back = ConnectResp::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert!(!back.accepted);
    assert_eq!(back.rejected_reason, "auth token: boom");
}

#[test]
fn mux_connect_error_ping_and_pong() {
    let mux_connect_error = MuxConnectError { error: "boom".to_string() };
    assert_eq!(hex(&mux_connect_error.marshal_msg(Vec::new()).unwrap()), "81a54572726f72a4626f6f6d");

    // pingMsg: map(1) "t" -> ext5 time (msg_gen.go:842-849)
    let ping_msg = PingMsg { time: t0() };
    let encoded = ping_msg.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("81a174{}", T_EXT.replace(' ', "")));
    let mut back = PingMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!(back.time, t0());

    // pongMsg: map(3) "nf" bool, "e" nil or str (allownil), "t" time (msg_gen.go:996-1013)
    let pong = PongMsg { not_found: true, err: None, time: t0() };
    let encoded = pong.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("83a26e66c3a165c0a174{}", T_EXT.replace(' ', "")));
    let mut back = PongMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!((back.not_found, back.err.clone(), back.time), (true, None, t0()));

    let pong = PongMsg { not_found: false, err: Some("x".to_string()), time: t0() };
    let encoded = pong.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("83a26e66c2a165a178a174{}", T_EXT.replace(' ', "")));
    let mut back = PongMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!(back.err.as_deref(), Some("x"));
}
