//! A corrupt or hostile length prefix is an error, never an allocation sized from the wire.
//!
//! Before the fix `MSS::UnmarshalMsg(b"\xdf\xff\xff\xff\xff")` called `HashMap::with_capacity(u32::MAX)` and the
//! process aborted with `memory allocation of 420906795024 bytes failed` (it only "worked" when the kernel
//! overcommitted that much). These tests would abort the whole test binary again if the pattern came back, so a green
//! run is the proof; the legitimate encodings are pinned next to them and must keep decoding.
use s3lite_grid::internal::grid::{MSS, Receiver, Sender, URLValues, encoded, new_array_of, ws, wsutil};
use s3lite_grid::internal::grid::handlers::RoundTripper;
use base64::Engine as _;

fn hostile_counts() -> Vec<Vec<u8>> {
    vec![
        b"\xdf\xff\xff\xff\xff".to_vec(),         // map32 of 2^32-1 entries, nothing behind it
        b"\xdd\xff\xff\xff\xff".to_vec(),         // array32 of 2^32-1 elements, nothing behind it
        b"\xdf\x00\x10\x00\x00\xa1k\xa1v".to_vec(), // 1M entries announced, one present
        b"\xdc\xff\xff\xc0".to_vec(),             // array16 of 65535 elements, one nil present
        b"\xde\xff\xff".to_vec(),                 // map16 of 65535 entries, nothing behind it
    ]
}

#[test]
fn a_hostile_map_or_array_count_is_an_error_for_the_registered_containers() {
    for junk in hostile_counts() {
        assert!(MSS::default().unmarshal_msg(&junk).is_err(), "MSS {junk:02x?}");
        assert!(URLValues::default().unmarshal_msg(&junk).is_err(), "URLValues {junk:02x?}");
        let mut arr = new_array_of(MSS::default).new();
        assert!(arr.unmarshal_msg(&junk).is_err(), "Array {junk:02x?}");
    }
    // the same inside a value: one URLValues key announcing 2^32-1 strings
    let mut nested = b"\x81\xa1k".to_vec();
    nested.extend_from_slice(b"\xdd\xff\xff\xff\xff");
    assert!(URLValues::default().unmarshal_msg(&nested).is_err());
}

#[test]
fn a_count_that_matches_the_bytes_behind_it_still_decodes() {
    let mut mss = MSS::default();
    mss.set("a", "1");
    mss.set("bb", "22");
    let encoded = mss.marshal_msg(Vec::new()).unwrap();
    let mut back = MSS::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(back.get_value("bb"), "22");
    // the tightest legal arrays/maps: one byte per element, two bytes per entry
    let mut arr = new_array_of(MSS::default).new();
    assert!(arr.unmarshal_msg(b"\x93\xc0\xc0\xc0").unwrap().is_empty());
    assert!(arr.unmarshal_msg(b"\xdc\x00\x02\xc0\xc0").unwrap().is_empty());
    assert!(URLValues::default().unmarshal_msg(b"\xde\x00\x01\xa1k\x90").unwrap().is_empty());
}

fn header(first: u8, len: u64) -> Vec<u8> {
    let mut header_bytes = vec![first, 0x7f];
    header_bytes.extend_from_slice(&len.to_be_bytes());
    header_bytes
}

#[tokio::test]
async fn a_websocket_frame_header_cannot_announce_more_than_the_cap() {
    for len in [(1u64 << 30) + 1, 1 << 40, 374_139_373_355, u64::MAX >> 1] {
        let test_header = ws::read_header(&mut &header(0x82, len)[..]).await;
        assert_eq!(test_header.unwrap_err().kind(), std::io::ErrorKind::InvalidData, "len {len}");
    }
    let ok = ws::read_header(&mut &header(0x82, 1 << 30)[..]).await.unwrap();
    assert_eq!(ok.length, 1 << 30);
    // control frames carry at most 125 bytes (RFC 6455 5.5)
    assert!(ws::read_header(&mut &[0x89u8, 126, 0, 126][..]).await.is_err());
    assert_eq!(ws::read_header(&mut &[0x89u8, 125][..]).await.unwrap().length, 125);
}

#[tokio::test]
async fn an_announced_length_does_not_reserve_memory_before_the_bytes_arrive() {
    use tokio::io::AsyncWriteExt;
    let (mut peer, mut local) = tokio::io::duplex(64);
    let mut frame = header(0x82, 1 << 29);
    frame.extend_from_slice(b"abc");
    peer.write_all(&frame).await.unwrap();
    drop(peer);
    // 512 MiB announced, 3 bytes sent, then EOF: a clean error, nothing sized from the header
    let err = wsutil::read_data(&mut local, ws::STATE_SERVER_SIDE).await.unwrap_err();
    let io = err.downcast_ref::<std::io::Error>().expect("an io error");
    assert_eq!(io.kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn a_frame_below_the_cap_is_read_unchanged() {
    use tokio::io::AsyncWriteExt;
    let body: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect(); // more than the pre-allocation bound
    let (mut peer, mut local) = tokio::io::duplex(1 << 16);
    let mut frame = header(0x82, body.len() as u64);
    frame.extend_from_slice(&body);
    let writer = tokio::spawn(async move { peer.write_all(&frame).await.unwrap() });
    let (got, op) = wsutil::read_data(&mut local, ws::STATE_SERVER_SIDE).await.unwrap();
    writer.await.unwrap();
    assert_eq!(op, ws::OP_BINARY);
    assert_eq!(got, body);
}
