//! The codecs of the grid messages (`Message`, `ConnectReq`, `ConnectResp`, `MuxConnectError`, `PingMsg`, `PongMsg`):
//! unknown fields are skipped, and every kind of damage to an encoding is an error, never a panic.
use anyhow::anyhow;
use s3lite_grid::internal::grid::{
    ConnectReq, ConnectResp, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_SUBROUTE, Flags,
    HandlerID, Message, MuxConnectError, OP_CONNECT, OP_CONNECT_RESPONSE, OP_MUX_CONNECT_ERROR,
    OP_PING, OP_PONG, OP_REQUEST, Op, PingMsg, PongMsg, Receiver, Sender,
};
use s3lite_grid::internal::grid::handlers::{HANDLER_TEST, RoundTripper, SubHandlerID};
use s3lite_grid::prelude::Result;
use base64::Engine as _;
use std::time::{Duration, SystemTime};

fn time() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)
}

fn connect_req() -> ConnectReq {
    ConnectReq { id: [9u8; 16], host: "http://node1:9000".into(), time: time(), token: "token".into() }
}

fn connect_resp() -> ConnectResp {
    ConnectResp { id: [5u8; 16], accepted: true, rejected_reason: "none".into() }
}

fn pong() -> PongMsg {
    PongMsg { not_found: true, err: Some("sick".into()), time: time() }
}

// Every strict prefix, and every byte replaced by values of other msgp types: an error or a read, never a panic.
fn survives_damage(name: &str, wire: &[u8], read: impl Fn(&[u8]) -> Result<usize, anyhow::Error>) {
    assert_eq!(read(wire).unwrap(), 0, "{name}: the encoding reads back whole");
    for length in 0..wire.len() {
        assert!(read(&wire[..length]).is_err(), "{name}: a prefix of {length} bytes is not a message");
    }
    for position in 0..wire.len() {
        for value in [0x00u8, 0x01, 0x7f, 0x80, 0x90, 0xa0, 0xa1, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc7, 0xca, 0xcc, 0xcd, 0xce, 0xcf, 0xd9, 0xdc, 0xde, 0xdf, 0xff] {
            let mut damaged = wire.to_vec();
            damaged[position] = value;
            let _ = read(&damaged);
        }
    }
}

// The same map with one more entry (key "Zz") at the end: what a newer node may send.
fn with_extra_field(wire: &[u8], value: &[u8]) -> Vec<u8> {
    assert_eq!(wire[0] & 0xf0, 0x80, "a fixmap");
    let mut extended = wire.to_vec();
    extended[0] += 1;
    extended.extend_from_slice(&[0xa2, b'Z', b'z']);
    extended.extend_from_slice(value);
    extended
}

// Values of every msgp family a newer node could put in a field this version does not know.
fn unknown_values() -> Vec<Vec<u8>> {
    vec![
        vec![0xc0],
        vec![0xc3],
        vec![0x2a],
        vec![0xcd, 0x01, 0x00],
        vec![0xa3, b'a', b'b', b'c'],
        vec![0xc4, 0x02, 1, 2],
        vec![0x92, 0x01, 0x81, 0xa1, b'k', 0x02],
        vec![0x81, 0xa1, b'k', 0x92, 0x01, 0x02],
        vec![0xd6, 0x05, 0, 0, 0, 0],
    ]
}

#[test]
fn connect_req_round_trips_skips_unknown_fields_and_survives_damage() {
    let wire = connect_req().marshal_msg(Vec::new()).unwrap();
    assert!(connect_req().msgsize() >= wire.len());
    let mut back = ConnectReq::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((back.id, back.host.as_str(), back.time, back.token.as_str()), ([9u8; 16], "http://node1:9000", time(), "token"));
    for value in unknown_values() {
        let mut extended = ConnectReq::default();
        assert!(extended.unmarshal_msg(&with_extra_field(&wire, &value)).unwrap().is_empty(), "{value:02x?}");
        assert_eq!(extended.host, "http://node1:9000");
    }
    survives_damage("ConnectReq", &wire, |bytes| ConnectReq::default().unmarshal_msg(bytes).map(<[u8]>::len));
    assert_eq!(connect_req().op(), OP_CONNECT);
}

#[test]
fn connect_resp_round_trips_skips_unknown_fields_and_survives_damage() {
    let wire = connect_resp().marshal_msg(Vec::new()).unwrap();
    assert!(connect_resp().msgsize() >= wire.len());
    let mut back = ConnectResp::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((back.id, back.accepted, back.rejected_reason.as_str()), ([5u8; 16], true, "none"));
    for value in unknown_values() {
        assert!(ConnectResp::default().unmarshal_msg(&with_extra_field(&wire, &value)).unwrap().is_empty(), "{value:02x?}");
    }
    survives_damage("ConnectResp", &wire, |bytes| ConnectResp::default().unmarshal_msg(bytes).map(<[u8]>::len));
    assert_eq!(connect_resp().op(), OP_CONNECT_RESPONSE);
}

fn assert_mux_connect_error_codec() {
    let error = MuxConnectError { error: "no such handler".into() };
    let wire = error.marshal_msg(Vec::new()).unwrap();
    assert!(error.msgsize() >= wire.len());
    let mut back = MuxConnectError::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(back.error, "no such handler");
    for value in unknown_values() {
        assert!(MuxConnectError::default().unmarshal_msg(&with_extra_field(&wire, &value)).unwrap().is_empty());
    }
    survives_damage("MuxConnectError", &wire, |bytes| MuxConnectError::default().unmarshal_msg(bytes).map(<[u8]>::len));
    assert_eq!(error.op(), OP_MUX_CONNECT_ERROR);
}

fn assert_ping_codec() {
    let ping = PingMsg { time: time() };
    let wire = ping.marshal_msg(Vec::new()).unwrap();
    assert!(ping.msgsize() >= wire.len());
    let mut back = PingMsg::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(back.time, time());
    for value in unknown_values() {
        assert!(PingMsg::default().unmarshal_msg(&with_extra_field(&wire, &value)).unwrap().is_empty());
    }
    survives_damage("PingMsg", &wire, |bytes| PingMsg::default().unmarshal_msg(bytes).map(<[u8]>::len));
    assert_eq!(ping.op(), OP_PING);
}

#[test]
fn mux_connect_error_and_ping_round_trip_skip_unknown_fields_and_survive_damage() {
    assert_mux_connect_error_codec();
    assert_ping_codec();
}

#[test]
fn pong_round_trips_with_and_without_an_error_and_survives_damage() {
    let wire = pong().marshal_msg(Vec::new()).unwrap();
    assert!(pong().msgsize() >= wire.len());
    let mut back = PongMsg::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((back.not_found, back.err.as_deref(), back.time), (true, Some("sick"), time()));
    let plain = PongMsg { time: time(), ..Default::default() };
    let wire_plain = plain.marshal_msg(Vec::new()).unwrap();
    let mut back = PongMsg { err: Some("stale".into()), ..Default::default() };
    assert!(back.unmarshal_msg(&wire_plain).unwrap().is_empty());
    assert_eq!(back.err, None);
    for value in unknown_values() {
        assert!(PongMsg::default().unmarshal_msg(&with_extra_field(&wire, &value)).unwrap().is_empty());
    }
    survives_damage("PongMsg", &wire, |bytes| PongMsg::default().unmarshal_msg(bytes).map(<[u8]>::len));
    survives_damage("PongMsg without error", &wire_plain, |bytes| PongMsg::default().unmarshal_msg(bytes).map(<[u8]>::len));
    assert_eq!(pong().op(), OP_PONG);
}

#[test]
fn message_round_trips_with_every_field_and_survives_damage() {
    let message = Message {
        mux_id: u64::MAX,
        seq: 70_000,
        deadline_ms: 1_000_000,
        handler: HANDLER_TEST,
        op: OP_REQUEST,
        flags: FLAG_EOF | FLAG_PAYLOAD_IS_ERR,
        payload: Some(b"payload".to_vec()),
    };
    let wire = message.marshal_msg(Vec::new()).unwrap();
    assert!(message.msgsize() >= wire.len());
    let mut back = Message::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((back.mux_id, back.seq, back.deadline_ms, back.handler, back.op, back.flags), (u64::MAX, 70_000, 1_000_000, HANDLER_TEST, OP_REQUEST, FLAG_EOF | FLAG_PAYLOAD_IS_ERR));
    assert_eq!(back.payload.as_deref(), Some(&b"payload"[..]));
    survives_damage("Message", &wire, |bytes| Message::default().unmarshal_msg(bytes).map(<[u8]>::len));

    // parse: a trailer shorter than the checksum, a subroute trailer that is too short
    let mut short = Message { flags: FLAG_CR_CXXH3, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    short.extend_from_slice(&[1, 2]);
    assert!(Message::default().parse(&short).unwrap_err().to_string().contains("want crc len 4"));
    let mut sub = Message { flags: FLAG_SUBROUTE, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    sub.extend_from_slice(&[1; 31]);
    assert!(Message::default().parse(&sub).unwrap_err().to_string().contains("want subroute len 32"));
    sub.push(1);
    let (route, rest) = Message::default().parse(&sub).map(|(route, rest)| (route, rest.len())).unwrap();
    assert_eq!((route, rest), (Some(SubHandlerID([1; 32])), 0));
}

#[test]
fn flags_are_set_and_cleared_as_a_set() {
    let mut flags = Flags(0);
    flags.set(FLAG_EOF | FLAG_SUBROUTE);
    assert!(flags & FLAG_EOF != Flags(0) && flags & FLAG_SUBROUTE != Flags(0));
    flags.clear(FLAG_EOF);
    assert_eq!(flags, FLAG_SUBROUTE);
}

#[test]
fn an_unknown_field_that_is_cut_or_not_msgpack_is_an_error_in_every_message() {
    let wires: Vec<(&str, Vec<u8>, Box<dyn Fn(&[u8]) -> bool>)> = vec![
        ("ConnectReq", connect_req().marshal_msg(Vec::new()).unwrap(), Box::new(|bytes| ConnectReq::default().unmarshal_msg(bytes).is_err())),
        ("ConnectResp", connect_resp().marshal_msg(Vec::new()).unwrap(), Box::new(|bytes| ConnectResp::default().unmarshal_msg(bytes).is_err())),
        ("MuxConnectError", MuxConnectError { error: "e".into() }.marshal_msg(Vec::new()).unwrap(), Box::new(|bytes| MuxConnectError::default().unmarshal_msg(bytes).is_err())),
        ("PingMsg", PingMsg { time: time() }.marshal_msg(Vec::new()).unwrap(), Box::new(|bytes| PingMsg::default().unmarshal_msg(bytes).is_err())),
        ("PongMsg", pong().marshal_msg(Vec::new()).unwrap(), Box::new(|bytes| PongMsg::default().unmarshal_msg(bytes).is_err())),
    ];
    for (name, wire, fails) in wires {
        assert!(fails(&with_extra_field(&wire, &[0xa3, b'a'])), "{name}: a string cut short");
        assert!(fails(&with_extra_field(&wire, &[0xdd, 0xff, 0xff, 0xff, 0xff])), "{name}: an array that is cut short");
    }
}

fn assert_times_before_the_epoch_round_trip() {
    // Go keeps seconds and positive nanoseconds: 1.5 s before the epoch is -2 s + 0.5 s
    for before in [Duration::new(1, 500_000_000), Duration::new(2, 0), Duration::new(86_400, 1)] {
        let ping = PingMsg { time: SystemTime::UNIX_EPOCH - before };
        let mut back = PingMsg::default();
        assert!(back.unmarshal_msg(&ping.marshal_msg(Vec::new()).unwrap()).unwrap().is_empty());
        assert_eq!(back.time, ping.time, "{before:?}");
    }
}

fn assert_flag_codes_are_one_byte() {
    let flags = Flags(200);
    let wire = flags.marshal_msg(Vec::new()).unwrap();
    assert_eq!(wire, vec![0xcc, 200]);
    let mut back = Flags::default();
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((back, flags.msgsize()), (flags, 2));
    assert!(HandlerID::default().unmarshal_msg(&[]).is_err());
    assert!(Op::default().unmarshal_msg(&[0xa0]).is_err());
    assert_eq!(Op(7).marshal_msg(Vec::new()).unwrap(), vec![7]);
    assert_eq!(HandlerID(200).msgsize(), 2);
}

#[test]
fn times_before_the_epoch_keep_their_nanoseconds_and_flag_codes_are_one_byte() {
    assert_times_before_the_epoch_round_trip();
    assert_flag_codes_are_one_byte();
}
