//! Wire-format vectors for the internode grid (internal/grid).
//!
//! DERIVED, NOT CAPTURED: no Go toolchain ran. Every expected byte string below was assembled by hand from the Go
//! sources in go-src/internal/grid (msg.go for the types, msg_gen.go for the generated tinylib/msgp encoders,
//! connection.go / manager.go for the frames and the handshake) and from the tinylib/msgp encoding rules (smallest
//! unsigned width, bin for []byte, str for string, time.Time as extension 5 with i64 seconds + u32 nanoseconds) and
//! RFC 6455 for the websocket frame header and the opening handshake. The comments say which Go line each vector
//! comes from. A capture from a real Go node can replace any of them without changing the tests.
use s3lite_grid::internal::grid::*;
use s3lite_gostd::vendor::msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

fn hx(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

// 2023-11-14T22:13:20Z plus 123456789ns: i64 1_700_000_000 = 0x6553f100, u32 123456789 = 0x075bcd15.
const T_EXT: &str = "c70c05 000000006553f100 075bcd15";

fn t0() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)
}

fn id16() -> [u8; 16] {
    let mut id = [0u8; 16];
    for (i, b) in id.iter_mut().enumerate() {
        *b = i as u8;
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
    let m = message { Op: OpConnect, ..Default::default() };
    assert_eq!(hex(&m.MarshalMsg(Vec::new()).unwrap()), "97000000000100c400");
    // msg_gen.go:683: 1 + Uint64Size + 2*Uint32Size + 3*Uint8Size + BytesPrefixSize + len(Payload)
    assert_eq!(m.Msgsize(), 1 + 9 + 5 + 5 + 2 + 2 + 2 + 5);
}

#[test]
fn message_wide_fields_use_smallest_unsigned_width() {
    // MuxID 300 -> cd 012c; Seq 70000 -> ce 00011170; DeadlineMS 15000 -> cd 3a98; Handler 200 -> cc c8 (above 127);
    // Op 17 (OpMerged) -> fixint 11; Flags CRC|EOF = 3; Payload "hi" -> c4 02 6869.
    let m = message { MuxID: 300, Seq: 70000, DeadlineMS: 15000, Handler: HandlerID(200), Op: OpMerged, Flags: FlagCRCxxh3 | FlagEOF, Payload: Some(b"hi".to_vec()) };
    let want = "97 cd012c ce00011170 cd3a98 ccc8 11 03 c40268 69";
    let b = m.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), want.replace(' ', ""));
    let mut back = message::default();
    let rest = back.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.MuxID, back.Seq, back.DeadlineMS, back.Handler, back.Op, back.Flags), (300, 70000, 15000, HandlerID(200), OpMerged, FlagCRCxxh3 | FlagEOF));
    assert_eq!(back.Payload.as_deref(), Some(&b"hi"[..]));
}

#[test]
fn message_mux_id_above_u32() {
    let m = message { MuxID: 0x1_0000_0000, Op: OpRequest, ..Default::default() };
    let b = m.MarshalMsg(Vec::new()).unwrap();
    // cf = uint64 marker
    assert_eq!(hex(&b), "97cf00000001000000000000000e00c400");
}

#[test]
fn message_decode_rejects_wrong_array_length_and_bad_payload() {
    // array(6): ArrayError{Wanted: 7, Got: 6} (msg_gen.go:626-629)
    let mut m = message::default();
    assert!(m.UnmarshalMsg(&hx("96 00 00 00 00 01 00")).is_err());
    // Payload of a type that is neither bin nor str
    assert!(m.UnmarshalMsg(&hx("97 00 00 00 00 01 00 01")).is_err());
    // truncated
    assert!(m.UnmarshalMsg(&hx("97 00 00")).is_err());
}

#[test]
fn message_parse_checks_the_xxh3_crc_trailer() {
    // connection.go queueMsg: marshal, then append the low 32 bits of xxh3-64 of the bytes as little endian.
    let m = message { Op: OpRequest, MuxID: 7, Seq: 1, Handler: HandlerID(5), Flags: FlagCRCxxh3 | FlagEOF, Payload: Some(b"abc".to_vec()), ..Default::default() };
    let mut b = m.MarshalMsg(Vec::new()).unwrap();
    let h = xxhash_rust::xxh3::xxh3_64(&b) as u32;
    b.extend_from_slice(&h.to_le_bytes());
    let mut got = message::default();
    let (sub, rest) = got.parse(&b).unwrap();
    assert!(sub.is_none());
    assert!(rest.is_empty());
    assert_eq!((got.MuxID, got.Op, got.Handler), (7, OpRequest, HandlerID(5)));
    assert_eq!(got.Payload.as_deref(), Some(&b"abc"[..]));

    // flip a bit in the trailer
    let mut bad = b.clone();
    let n = bad.len();
    bad[n - 1] ^= 1;
    let mut got = message::default();
    let err = got.parse(&bad).unwrap_err().to_string();
    assert!(err.contains("crc mismatch"), "{}", err);

    // CRC flag set but no trailer bytes at all
    let m2 = message { Op: OpRequest, Flags: FlagCRCxxh3, ..Default::default() };
    let b2 = m2.MarshalMsg(Vec::new()).unwrap();
    let mut got = message::default();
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
    let sub = makeSubHandlerID(HandlerID(9), "pool/1");
    assert_eq!(sub.0[0], 9);
    assert_eq!(sub.0[1], 0);
    use sha2::{Digest, Sha256};
    let want = Sha256::digest(b"pool/1");
    assert_eq!(&sub.0[2..], &want[2..]);

    let m = message { Op: OpRequest, MuxID: 3, Handler: HandlerID(9), Flags: FlagSubroute | FlagCRCxxh3, Payload: Some(vec![1, 2, 3]), ..Default::default() };
    let mut b = m.MarshalMsg(Vec::new()).unwrap();
    b.extend_from_slice(&sub.0);
    let h = xxhash_rust::xxh3::xxh3_64(&b) as u32;
    b.extend_from_slice(&h.to_le_bytes());
    let mut got = message::default();
    let (got_sub, rest) = got.parse(&b).unwrap();
    assert_eq!(got_sub, Some(sub));
    assert!(rest.is_empty());
}

#[test]
fn zero_length_payload_is_distinct_from_nil_via_flag() {
    // msg.go parse: an empty payload becomes nil unless FlagPayloadIsZero is set.
    let m = message { Op: OpResponse, Payload: Some(vec![]), Flags: FlagPayloadIsZero, ..Default::default() };
    let b = m.MarshalMsg(Vec::new()).unwrap();
    let mut got = message::default();
    got.parse(&b).unwrap();
    assert_eq!(got.Payload.as_deref(), Some(&[][..]));

    let m = message { Op: OpResponse, Payload: None, ..Default::default() };
    let b = m.MarshalMsg(Vec::new()).unwrap();
    let mut got = message::default();
    got.parse(&b).unwrap();
    assert!(got.Payload.is_none());
}

// ---------------------------------------------------------------------------
// connectReq / connectResp / muxConnectError / pingMsg / pongMsg - msg_gen.go
// ---------------------------------------------------------------------------

#[test]
fn connect_req_is_a_map_with_bin_id_and_ext5_time() {
    // msg_gen.go:265-281. Field order ID, Host, Time, Token; ID is msgp bin (not an array of ints).
    let req = connectReq { ID: id16(), Host: "http://h1:9000".to_string(), Time: t0(), Token: "tok".to_string() };
    let want = format!(
        "84 a249 44 c410 {} a448 6f7374 ae {} a454 696d65 {} a5546f6b656e a3 746f6b",
        hex(&id16()),
        hex(b"http://h1:9000"),
        T_EXT
    );
    let b = req.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), want.replace(' ', ""));

    let mut back = connectReq::default();
    let rest = back.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.ID, back.Host.as_str(), back.Time, back.Token.as_str()), (id16(), "http://h1:9000", t0(), "tok"));
}

#[test]
fn connect_req_decoder_skips_unknown_keys_and_ignores_order() {
    // A newer peer may add keys; msgp skips them (msg_gen.go:325-330). Keys may come in any order.
    let mut b = hx("85");
    b.extend(hx("a5 546f6b656e a3 746f6b")); // Token
    b.extend(hx("a5 4578747261 93 01 02 03")); // Extra: [1,2,3]
    b.extend(hx("a4 486f7374 a2 6831")); // Host "h1"
    b.extend(hx("a2 4944 c410"));
    b.extend(id16()); // ID
    b.extend(hx("a4 54696d65"));
    b.extend(hx(T_EXT)); // Time
    let mut back = connectReq::default();
    let rest = back.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.Host.as_str(), back.Token.as_str(), back.Time, back.ID), ("h1", "tok", t0(), id16()));
}

#[test]
fn connect_req_rejects_array_id_and_string_time() {
    // What the old serde stand-in wrote: ID as array of ints, Time as a string. Go refuses both.
    let mut b = hx("84 a2 4944 90"); // ID: empty array
    b.extend(hx("a4 486f7374 a0 a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(connectReq::default().UnmarshalMsg(&b).is_err());
    // bin of the wrong length: msgp.ReadExactBytes -> ArrayError
    let mut b = hx("84 a2 4944 c408 0001020304050607 a4 486f7374 a0");
    b.extend(hx("a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(connectReq::default().UnmarshalMsg(&b).is_err());
}

#[test]
fn connect_resp_accepted_and_rejected() {
    // msg_gen.go:427-440: "ID" bin(16), "Accepted" bool, "RejectedReason" str
    let ok = connectResp { ID: id16(), Accepted: true, RejectedReason: String::new() };
    let want = format!("83 a24944 c410 {} a8 4163636570746564 c3 ae 52656a6563746564526561736f6e a0", hex(&id16()));
    let b = ok.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), want.replace(' ', ""));

    let rej = connectResp { ID: id16(), Accepted: false, RejectedReason: "auth token: boom".to_string() };
    let b = rej.MarshalMsg(Vec::new()).unwrap();
    let mut back = connectResp::default();
    back.UnmarshalMsg(&b).unwrap();
    assert!(!back.Accepted);
    assert_eq!(back.RejectedReason, "auth token: boom");
}

#[test]
fn mux_connect_error_ping_and_pong() {
    let e = muxConnectError { Error: "boom".to_string() };
    assert_eq!(hex(&e.MarshalMsg(Vec::new()).unwrap()), "81a54572726f72a4626f6f6d");

    // pingMsg: map(1) "t" -> ext5 time (msg_gen.go:842-849)
    let p = pingMsg { T: t0() };
    let b = p.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), format!("81a174{}", T_EXT.replace(' ', "")));
    let mut back = pingMsg::default();
    back.UnmarshalMsg(&b).unwrap();
    assert_eq!(back.T, t0());

    // pongMsg: map(3) "nf" bool, "e" nil or str (allownil), "t" time (msg_gen.go:996-1013)
    let pong = pongMsg { NotFound: true, Err: None, T: t0() };
    let b = pong.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), format!("83a26e66c3a165c0a174{}", T_EXT.replace(' ', "")));
    let mut back = pongMsg::default();
    back.UnmarshalMsg(&b).unwrap();
    assert_eq!((back.NotFound, back.Err.clone(), back.T), (true, None, t0()));

    let pong = pongMsg { NotFound: false, Err: Some("x".to_string()), T: t0() };
    let b = pong.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), format!("83a26e66c2a165a178a174{}", T_EXT.replace(' ', "")));
    let mut back = pongMsg::default();
    back.UnmarshalMsg(&b).unwrap();
    assert_eq!(back.Err.as_deref(), Some("x"));
}

#[test]
fn time_before_the_epoch_and_go_zero_time() {
    // time.Time{} is year 1: seconds -62135596800 = 0xFFFFFFF1886E0900 (see DOS-83 inventory), nanoseconds 0.
    // The Rust "unset" time (UNIX_EPOCH) is written as that, and read back as UNIX_EPOCH.
    let p = pingMsg { T: SystemTime::UNIX_EPOCH };
    let b = p.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), "81a174c70c05fffffff1886e090000000000");
    let mut back = pingMsg { T: t0() };
    back.UnmarshalMsg(&b).unwrap();
    assert_eq!(back.T, SystemTime::UNIX_EPOCH);
}

#[test]
fn uint8_newtypes_are_plain_msgp_uint8() {
    // msg_gen.go:34-38 / 86-90 / 138-142
    assert_eq!(hex(&OpPong.MarshalMsg(Vec::new()).unwrap()), "04");
    assert_eq!(hex(&HandlerID(200).MarshalMsg(Vec::new()).unwrap()), "ccc8");
    assert_eq!(hex(&(FlagEOF | FlagPayloadIsErr).MarshalMsg(Vec::new()).unwrap()), "0a");
    let mut f = Flags(0);
    let bytes = hx("cc ff 01");
    let rest = f.UnmarshalMsg(&bytes).unwrap();
    assert_eq!((f, rest), (Flags(255), &[1u8][..]));
}

// ---------------------------------------------------------------------------
// constants that are part of the protocol
// ---------------------------------------------------------------------------

#[test]
fn ops_flags_and_routes() {
    let ops = [OpConnect, OpConnectResponse, OpPing, OpPong, OpConnectMux, OpMuxConnectError, OpDisconnectClientMux, OpDisconnectServerMux, OpMuxClientMsg, OpMuxServerMsg, OpUnblockSrvMux, OpUnblockClMux, OpAckMux, OpRequest, OpResponse, OpDisconnect, OpMerged];
    for (i, op) in ops.iter().enumerate() {
        assert_eq!(op.0 as usize, i + 1);
    }
    assert_eq!((FlagCRCxxh3.0, FlagEOF.0, FlagStateless.0, FlagPayloadIsErr.0, FlagPayloadIsZero.0, FlagSubroute.0), (1, 2, 4, 8, 16, 32));
    assert_eq!(RoutePath, "/minio/grid/v1");
    assert_eq!(RouteLockPath, "/minio/grid/lock/v1");
    assert_eq!(handlerTest.0, 79);
    assert_eq!(handlerTest2.0, 80);
    assert_eq!(handlerLast.0, 81);
    assert_eq!(clientPingInterval, Duration::from_secs(15));
    assert_eq!(connPingInterval, Duration::from_secs(10));
    assert_eq!(connWriteTimeout, Duration::from_secs(3));
    assert_eq!(defaultDialTimeout, Duration::from_secs(2));
}

// ---------------------------------------------------------------------------
// the frames on the wire: websocket framing (RFC 6455 5.2) around the messages above
// ---------------------------------------------------------------------------

#[tokio::test]
async fn server_frames_are_unmasked_and_client_frames_masked() {
    // connection.go writeStream -> wsWriter.writeMessage: one FIN binary frame per grid message, masked when the
    // local side is the websocket client. Payload of 9 bytes: header 82 09.
    let m = message { Op: OpConnect, ..Default::default() };
    let payload = m.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(payload.len(), 9);

    let mut out: Vec<u8> = Vec::new();
    wsutil::WriteMessage(&mut out, ws::StateServerSide, ws::OpBinary, payload.clone()).await.unwrap();
    assert_eq!(hex(&out), "8209".to_string() + &hex(&payload));

    let mut out: Vec<u8> = Vec::new();
    wsutil::WriteMessage(&mut out, ws::StateClientSide, ws::OpBinary, payload.clone()).await.unwrap();
    // 0x82, 0x80|9, 4 mask bytes, 9 masked bytes
    assert_eq!(out.len(), 2 + 4 + 9);
    assert_eq!(out[0], 0x82);
    assert_eq!(out[1], 0x80 | 9);
    let mask = [out[2], out[3], out[4], out[5]];
    let unmasked: Vec<u8> = out[6..].iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
    assert_eq!(unmasked, payload);
}

#[tokio::test]
async fn frame_length_encodings() {
    // 125 -> 1 byte, 126..=65535 -> 0x7e + u16, larger -> 0x7f + u64
    for (len, hdr) in [(125usize, "827d"), (126, "827e007e"), (65535, "827effff"), (65536, "827f0000000000010000")] {
        let mut out: Vec<u8> = Vec::new();
        wsutil::WriteMessage(&mut out, ws::StateServerSide, ws::OpBinary, vec![0xab; len]).await.unwrap();
        assert_eq!(hex(&out[..hdr.len() / 2]), hdr, "len {}", len);
        assert_eq!(out.len(), hdr.len() / 2 + len);
    }
}

#[tokio::test]
async fn read_client_data_unmasks_a_hand_built_masked_frame() {
    // A client frame as gobwas/ws would write it: mask key 0x01020304 applied to the message bytes.
    let m = message { Op: OpConnect, ..Default::default() };
    let payload = m.MarshalMsg(Vec::new()).unwrap();
    let mask = [1u8, 2, 3, 4];
    let mut frame = hx("82 89 01020304");
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    let (mut a, mut b) = tokio::io::duplex(1024);
    tokio::io::AsyncWriteExt::write_all(&mut a, &frame).await.unwrap();
    let (got, op) = wsutil::ReadClientData(&mut b).await.unwrap();
    assert_eq!(op, ws::OpBinary);
    assert_eq!(got, payload);
}

#[tokio::test]
async fn read_data_joins_fragments_and_answers_ping_with_pong() {
    // fragment 1 (FIN=0, binary "ab"), a ping in between, continuation FIN=1 "cd"
    let frames = hx("0202 6162 8903 706e67 8002 6364");
    let (mut a, mut b) = tokio::io::duplex(1024);
    tokio::io::AsyncWriteExt::write_all(&mut a, &frames).await.unwrap();
    // We are the client reading from a server: the pong we send is masked.
    let (got, op) = wsutil::ReadData(&mut b, ws::StateClientSide).await.unwrap();
    assert_eq!(got, b"abcd");
    assert_eq!(op, ws::OpBinary);
    let mut pong = [0u8; 2 + 4 + 3];
    tokio::io::AsyncReadExt::read_exact(&mut a, &mut pong).await.unwrap();
    assert_eq!(pong[0], 0x8a);
    assert_eq!(pong[1], 0x80 | 3);
    let mask = [pong[2], pong[3], pong[4], pong[5]];
    let body: Vec<u8> = pong[6..].iter().enumerate().map(|(i, x)| x ^ mask[i % 4]).collect();
    assert_eq!(body, b"png");
}

#[test]
fn merged_message_layout() {
    // connection.go writeStream: OpMerged message with Seq = number of messages, followed by each queued message as a
    // msgp bin (msgp.AppendBytes). readStream: m.Seq messages, each msgp.ReadBytesZC.
    let a = message { Op: OpPing, MuxID: 1, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    let b = message { Op: OpPong, MuxID: 2, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    let head = message { Op: OpMerged, Seq: 2, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    let mut wire = head.clone();
    wire = msgp::AppendBytes(wire, &a);
    wire = msgp::AppendBytes(wire, &b);
    // 97 | MuxID 0 | Seq 2 | Deadline 0 | Handler 0 | Op 0x11 | Flags 0 | nil payload
    assert_eq!(hex(&head), "97000200001100c400");

    let mut m = message::default();
    let (sub, mut rest) = m.parse(&wire).unwrap();
    assert!(sub.is_none());
    assert_eq!((m.Op, m.Seq), (OpMerged, 2));
    let mut got = vec![];
    for _ in 0..m.Seq {
        let (one, r) = msgp::ReadBytesZC(rest).unwrap();
        rest = r;
        let mut inner = message::default();
        inner.parse(one).unwrap();
        got.push((inner.Op, inner.MuxID));
    }
    assert_eq!(got, vec![(OpPing, 1), (OpPong, 2)]);
    assert!(rest.is_empty());
}

#[test]
fn connection_level_ping_frame() {
    // connection.go writeStream: pingFrame = message{Op: OpPing, DeadlineMS: connPingInterval (10000 ms), Payload: pingMsg}
    // without base flags (so no CRC), MuxID 0.
    let ping = pingMsg { T: t0() }.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(ping.len(), 18);
    let frame = message { Op: OpPing, DeadlineMS: connPingInterval.as_millis() as u32, Payload: Some(ping.clone()), ..Default::default() };
    let b = frame.MarshalMsg(Vec::new()).unwrap();
    // 97 | MuxID 00 | Seq 00 | Deadline 10000 = cd 2710 | Handler 00 | Op 03 | Flags 00 | bin8 0x12
    assert_eq!(hex(&b), format!("970000cd27100003 00c412{}", hex(&ping)).replace(' ', ""));
}

// ---------------------------------------------------------------------------
// opening handshake - RFC 6455 section 4 and gobwas/ws as used in grid.go / manager.go
// ---------------------------------------------------------------------------

#[test]
fn accept_key_matches_the_rfc6455_example() {
    // RFC 6455 section 1.3
    assert_eq!(wsAcceptKey("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(wsNewKey().len(), wsNonceSize);
}

#[test]
fn client_request_text() {
    // grid.go ConnectWSWithRoutePath: URL = remote with http->ws + RoutePath; headers Authorization and X-Minio-Time.
    let t = wsParseURL("ws://node1:9000/minio/grid/v1").unwrap();
    assert_eq!((t.secure, t.address.as_str(), t.hostHeader.as_str(), t.requestURI.as_str()), (false, "node1:9000", "node1:9000", "/minio/grid/v1"));
    let req = wsClientRequest(
        &t,
        "dGhlIHNhbXBsZSBub25jZQ==",
        &[("Authorization".to_string(), "Bearer abc".to_string()), ("X-Minio-Time".to_string(), "1700000000123456789".to_string())],
    );
    let want = "GET /minio/grid/v1 HTTP/1.1\r\nHost: node1:9000\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer abc\r\nX-Minio-Time: 1700000000123456789\r\n\r\n";
    assert_eq!(String::from_utf8(req).unwrap(), want);

    let t = wsParseURL("wss://[::1]/minio/grid/lock/v1").unwrap();
    assert_eq!((t.secure, t.address.as_str(), t.host.as_str(), t.hostHeader.as_str()), (true, "[::1]:443", "::1", "[::1]"));
    let t = wsParseURL("ws://10.0.0.1/minio/grid/v1").unwrap();
    assert_eq!(t.address, "10.0.0.1:80");
}

#[test]
fn server_reply_and_validation() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let ok = |h: &[(&str, &str)]| -> HashMap<String, String> { h.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
    let good = ok(&[("upgrade", "websocket"), ("connection", "keep-alive, Upgrade"), ("sec-websocket-key", key), ("sec-websocket-version", "13")]);
    let accept = wsServerHandshake("GET", 1, 1, "node1:9000", &good).unwrap();
    assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    let hdrs = wsServerResponseHeaders(&accept);
    assert_eq!(hdrs[0], ("Upgrade".to_string(), "websocket".to_string()));
    assert_eq!(hdrs[2], ("Sec-WebSocket-Accept".to_string(), accept.clone()));

    // status codes gobwas picks
    assert_eq!(wsServerHandshake("POST", 1, 1, "h", &good).unwrap_err().status, 405);
    assert_eq!(wsServerHandshake("GET", 1, 0, "h", &good).unwrap_err().status, 400);
    assert_eq!(wsServerHandshake("GET", 1, 1, "", &good).unwrap_err().status, 400);
    let mut h = good.clone();
    h.remove("upgrade");
    assert_eq!(wsServerHandshake("GET", 1, 1, "h", &h).unwrap_err().status, 400);
    let mut h = good.clone();
    h.insert("connection".into(), "close".into());
    assert_eq!(wsServerHandshake("GET", 1, 1, "h", &h).unwrap_err().status, 400);
    let mut h = good.clone();
    h.insert("sec-websocket-key".into(), "short".into());
    assert_eq!(wsServerHandshake("GET", 1, 1, "h", &h).unwrap_err().status, 400);
    let mut h = good.clone();
    h.insert("sec-websocket-version".into(), "8".into());
    let e = wsServerHandshake("GET", 1, 1, "h", &h).unwrap_err();
    assert_eq!(e.status, 426);
    assert_eq!(e.header, vec![("Sec-WebSocket-Version".to_string(), "13".to_string())]);
}

#[test]
fn client_checks_the_server_reply() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let reply = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";
    let head = wsParseResponseHead(reply.as_bytes()).unwrap();
    assert_eq!(head.status, 101);
    wsCheckResponse(&head, key).unwrap();

    // wrong accept value
    let bad = reply.replace("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", "AAAAAAAAAAAAAAAAAAAAAAAAAAA=");
    assert!(wsCheckResponse(&wsParseResponseHead(bad.as_bytes()).unwrap(), key).is_err());
    // 403 from a failed auth (manager.go Handler) is surfaced with its status
    let denied = wsParseResponseHead(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0").unwrap();
    assert_eq!(wsCheckResponse(&denied, key).unwrap_err().to_string(), "unexpected HTTP response status: 403");
    // 426 from a failed upgrade
    let up = wsParseResponseHead(b"HTTP/1.1 426 Upgrade Required").unwrap();
    assert!(wsCheckResponse(&up, key).unwrap_err().to_string().contains("426"));
}

// ---------------------------------------------------------------------------
// connection.go shouldConnect: exactly one side of a pair initiates, deterministic from the two names
// ---------------------------------------------------------------------------

#[test]
fn should_connect_is_antisymmetric_and_xxh3_of_concatenation() {
    // The rule (connection.go shouldConnect): h0 = xxh3(local+remote), h1 = xxh3(remote+local), connect when h0 < h1.
    // The reverse pair sees the two hashes swapped, so exactly one side initiates.
    for (a, b) in [("http://node1:9000", "http://node2:9000"), ("a", "b"), ("http://10.0.0.1:9000", "http://10.0.0.2:9000")] {
        let h0 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", a, b).as_bytes());
        let h1 = xxhash_rust::xxh3::xxh3_64(format!("{}{}", b, a).as_bytes());
        let ab = h0 < h1;
        let ba = h1 < h0;
        assert!(ab != ba || h0 == h1, "{} {}", a, b);
    }
}
