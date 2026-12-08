//! The gob layer of the peer REST results: the types that the reference nodes read and write in the real gob format,
//! the framing of every other type, and what the decoder does with streams that are cut, damaged or hostile.
use s3lite_admin_types as admin_types;
use s3lite_rpc_client::gob::{new_decoder, new_encoder};
use std::collections::HashMap;
use std::io::Cursor;

fn encoded<T: serde::Serialize>(values: &[T]) -> Vec<u8> {
    let mut buffer = Vec::new();
    {
        let mut encoder = new_encoder(&mut buffer);
        for value in values {
            encoder.encode_value(value).unwrap();
        }
    }
    buffer
}

fn decode_all<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Vec<T> {
    let mut decoder = new_decoder(Cursor::new(bytes.to_vec()));
    let mut out = vec![];
    while let Ok(value) = decoder.decode_value::<T>() {
        out.push(value);
    }
    out
}

// The object speedtest result of the perf tests: the gob layer knows it by its name, which the type of the admin crate
// shares (that one has other fields and does not cross the grid in gob format).
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[allow(non_snake_case)]
struct SpeedTestResult {
    Endpoint: String,
    Uploads: u64,
    Downloads: u64,
    UploadTimes: admin_types::TimeDurations,
    DownloadTimes: admin_types::TimeDurations,
    DownloadTTFB: admin_types::TimeDurations,
    Error: String,
}

fn speed() -> SpeedTestResult {
    let times = |nanos: &[u64]| admin_types::TimeDurations(nanos.iter().map(|n| std::time::Duration::from_nanos(*n)).collect());
    SpeedTestResult { Endpoint: "e".into(), Uploads: 1, Downloads: 2, UploadTimes: times(&[5, 6]), DownloadTimes: times(&[7]), DownloadTTFB: times(&[]), Error: "x".into() }
}

fn drive_speed() -> admin_types::DriveSpeedTestResult {
    admin_types::DriveSpeedTestResult {
        version: "v1".into(),
        endpoint: "node1:9000".into(),
        drive_perf: vec![
            admin_types::DrivePerf { path: "/data/1".into(), read_throughput: 300_000_000, write_throughput: 200_000_000, error: String::new() },
            admin_types::DrivePerf { path: "/data/2".into(), read_throughput: 0, write_throughput: 0, error: "disk gone".into() },
        ],
        error: "partial".into(),
    }
}

fn netperf() -> admin_types::NetperfNodeResult {
    admin_types::NetperfNodeResult { endpoint: "node2".into(), tx: 1 << 40, rx: 12, error: String::new() }
}

fn mrf(object: &str) -> admin_types::ReplicationMRF {
    admin_types::ReplicationMRF { node_name: "n".into(), bucket: "b".into(), object: object.into(), version_id: "v".into(), retry_count: -3, err: "late".into() }
}

// The values come back as they went in (compared by their JSON, as the types do not all compare).
fn round_trips<T: serde::Serialize + serde::de::DeserializeOwned>(values: Vec<T>) {
    let back = decode_all::<T>(&encoded(&values));
    assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&values).unwrap());
}

#[test]
fn the_reference_types_round_trip_with_their_values_and_with_zero_values() {
    round_trips(vec![drive_speed()]);
    round_trips(vec![admin_types::DriveSpeedTestResult::default()]);
    round_trips(vec![netperf()]);
    round_trips(vec![admin_types::NetperfNodeResult::default()]);
    // several values on one stream: the type definitions are sent once
    round_trips(vec![mrf("o1"), mrf("o2"), mrf("o3")]);
    round_trips(vec![admin_types::SiteNetPerfNodeResult { endpoint: "e".into(), tx: 5, tx_total_duration: std::time::Duration::from_nanos(7), rx: 9, rx_total_duration: std::time::Duration::from_nanos(11), total_conn: 3, error: "x".into() }]);
    round_trips(vec![speed()]);
    round_trips(vec![HashMap::from([("cpu".to_string(), vec![1u8, 2, 3]), ("mem".to_string(), vec![])])]);
    round_trips(vec![HashMap::<String, Vec<u8>>::new()]);
}

#[test]
fn types_that_only_rust_nodes_exchange_travel_in_a_length_prefixed_frame() {
    let values = vec![vec!["a".to_string(), "b".to_string()], vec![]];
    let stream = encoded(&values);
    let first = u32::from_be_bytes(stream[..4].try_into().unwrap()) as usize;
    assert_eq!(rmp_serde::from_slice::<Vec<String>>(&stream[4..4 + first]).unwrap(), values[0]);
    assert_eq!(decode_all::<Vec<String>>(&stream), values);
}

#[test]
fn a_frame_that_is_cut_too_large_or_not_msgpack_is_an_error_with_a_reason() {
    let read = |bytes: Vec<u8>| new_decoder(Cursor::new(bytes)).decode_value::<Vec<String>>().unwrap_err().to_string();
    assert_eq!(read(vec![]), "EOF");
    for cut in 1..4 {
        assert_eq!(read(vec![0, 0, 0, 5][..cut].to_vec()), "unexpected EOF");
    }
    assert_eq!(read(vec![0, 0, 0, 5, 1, 2]), "unexpected EOF");
    assert_eq!(read(u32::MAX.to_be_bytes().to_vec()), "gob: message too large");
    assert!(read(vec![0, 0, 0, 1, 0xc1]).starts_with("gob: decode:"));
}

// Every strict prefix of a stream is an error; every single byte replaced by every other value decodes to an error
// or to some value, and never panics or hangs.
fn survives_damage<T: serde::de::DeserializeOwned>(stream: &[u8]) {
    for length in 0..stream.len() {
        let mut decoder = new_decoder(Cursor::new(stream[..length].to_vec()));
        let mut values = 0;
        while decoder.decode_value::<T>().is_ok() {
            values += 1;
            assert!(values < 1000);
        }
    }
    for position in 0..stream.len() {
        for value in 0..=255u8 {
            let mut damaged = stream.to_vec();
            damaged[position] = value;
            let mut decoder = new_decoder(Cursor::new(damaged));
            let mut values = 0;
            while decoder.decode_value::<T>().is_ok() {
                values += 1;
                assert!(values < 1000);
            }
        }
    }
}

#[test]
fn damaged_gob_streams_end_in_errors_never_in_panics() {
    survives_damage::<admin_types::DriveSpeedTestResult>(&encoded(&[drive_speed(), drive_speed()]));
    survives_damage::<admin_types::NetperfNodeResult>(&encoded(&[netperf()]));
    survives_damage::<admin_types::ReplicationMRF>(&encoded(&[mrf("o1"), mrf("o2")]));
    survives_damage::<HashMap<String, Vec<u8>>>(&encoded(&[HashMap::from([("cpu".to_string(), vec![1u8, 2, 3])])]));
    survives_damage::<SpeedTestResult>(&encoded(&[speed()]));
    survives_damage::<Vec<String>>(&encoded(&[vec!["a".to_string()]]));
}

// gob streams written by hand: the lengths and numbers of the wire format that a reference node could get
// wrong.
fn gob_uint(value: u64) -> Vec<u8> {
    if value < 128 {
        return vec![value as u8];
    }
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|byte| **byte == 0).count();
    [&[(256 - (8 - skip)) as u8][..], &bytes[skip..]].concat()
}

fn gob_message(body: &[u8]) -> Vec<u8> {
    [gob_uint(body.len() as u64), body.to_vec()].concat()
}

#[test]
fn hand_written_streams_report_what_is_wrong_with_them() {
    let read = |bytes: &[u8]| new_decoder(Cursor::new(bytes.to_vec())).decode_value::<admin_types::NetperfNodeResult>().unwrap_err().to_string();
    // a message length that is no length, or announces more than any message is
    assert_eq!(read(&[0x80]), "gob: bad message length");
    assert_eq!(read(&[0xf7, 1, 2]), "gob: bad message length");
    assert_eq!(read(&[0xf8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), "gob: message too large");
    assert_eq!(read(&[0xfe, 1]), "unexpected EOF");
    // a value of a type whose definition was never sent (type id 70)
    assert_eq!(read(&gob_message(&[0xff, 0x8c, 0x00])), "gob: unknown type id 70");
    // a definition (type id -65) of a kind this port does not know (arrays), an empty one and one that is cut off
    assert_eq!(read(&gob_message(&[0xff, 0x81, 0x01])), "gob: unsupported type definition");
    assert_eq!(read(&gob_message(&[0xff, 0x81, 0x00])), "gob: empty type definition");
    assert_eq!(read(&gob_message(&[0xff, 0x81, 0x03])), "unexpected EOF");
}

#[test]
fn a_frame_above_the_limit_of_the_encoder_is_refused_and_a_writer_that_fails_is_an_error() {
    let mut buffer = Vec::new();
    let error = new_encoder(&mut buffer).with_max_frame(4).encode_value(&vec!["a long enough value".to_string()]).unwrap_err();
    assert_eq!(error.to_string(), "gob: encoded message too large");
    assert!(buffer.is_empty());
    new_encoder(&mut buffer).with_max_frame(4096).encode_value(&vec!["short".to_string()]).unwrap();
    assert!(!buffer.is_empty());

    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("the connection is gone"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert!(new_encoder(Broken).encode_value(&vec!["x".to_string()]).unwrap_err().to_string().contains("connection is gone"));
    // the types are written natively: the writer fails for them too
    assert!(new_encoder(Broken).encode_value(&HashMap::from([("k".to_string(), vec![1u8])])).unwrap_err().to_string().contains("connection is gone"));
}

#[test]
fn a_decoder_with_a_small_limit_refuses_what_is_above_it_and_a_reader_that_fails_is_an_error() {
    let stream = encoded(&[vec!["a long enough value".to_string()]]);
    let error = new_decoder(Cursor::new(stream)).with_max_frame(4).decode_value::<Vec<String>>().unwrap_err();
    assert_eq!(error.to_string(), "gob: message too large");

    struct Broken(usize);
    impl std::io::Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::Error::other("the connection broke"));
            }
            self.0 -= 1;
            buffer[0] = 0;
            Ok(1)
        }
    }
    // a header that is read whole, then a body whose read fails: not an end of the input but the failure of the reader
    let mut header_then_failure = new_decoder(Broken(3));
    assert!(header_then_failure.decode_value::<Vec<String>>().is_err());
    let mut failing_at_once = new_decoder(Broken(0));
    assert!(failing_at_once.decode_value::<Vec<String>>().unwrap_err().to_string().contains("connection broke"));
}

// Types that refuse to serialize or to deserialize: one named like a type (it takes the gob path of the types), one that
// travels in a frame.
mod refusing {
    pub struct NetperfNodeResult;
    pub struct Framed;

    macro_rules! refuse {
        ($t:ty) => {
            impl serde::Serialize for $t {
                fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                    Err(serde::ser::Error::custom("no value"))
                }
            }
            impl<'de> serde::Deserialize<'de> for $t {
                fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
                    Err(serde::de::Error::custom("no value"))
                }
            }
        };
    }
    refuse!(NetperfNodeResult);
    refuse!(Framed);
}

#[test]
fn a_value_that_cannot_be_serialized_or_deserialized_is_an_error_of_the_gob_layer() {
    let mut buffer = Vec::new();
    for error in [new_encoder(&mut buffer).encode_value(&refusing::NetperfNodeResult).unwrap_err(), new_encoder(&mut buffer).encode_value(&refusing::Framed).unwrap_err()] {
        assert!(error.to_string().starts_with("gob: encode:"), "{error}");
    }
    assert!(buffer.is_empty());
    let stream = encoded(&[netperf()]);
    let error = new_decoder(Cursor::new(stream)).decode_value::<refusing::NetperfNodeResult>().err().unwrap();
    assert!(error.to_string().starts_with("gob: decode:"), "{error}");
}

#[test]
fn a_reader_that_fails_inside_a_frame_is_an_error_that_is_not_an_end_of_input() {
    struct HeaderThenFailure(Vec<u8>);
    impl std::io::Read for HeaderThenFailure {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(std::io::Error::other("the connection broke"));
            }
            let n = buffer.len().min(self.0.len());
            buffer[..n].copy_from_slice(&self.0[..n]);
            self.0.drain(..n);
            Ok(n)
        }
    }
    let error = new_decoder(HeaderThenFailure(vec![0, 0, 0, 3])).decode_value::<Vec<String>>().unwrap_err();
    assert!(error.to_string().contains("the connection broke"), "{error}");
    // for the types the first byte of a message is the one that fails
    let error = new_decoder(HeaderThenFailure(vec![])).decode_value::<admin_types::NetperfNodeResult>().unwrap_err();
    assert!(error.to_string().contains("the connection broke"), "{error}");
}

#[test]
fn basic_values_of_the_other_types_a_struct_may_carry_are_read_and_dropped() {
    let read = |bytes: &[u8]| new_decoder(Cursor::new(bytes.to_vec())).decode_value::<admin_types::NetperfNodeResult>();
    // a bool (type id 1) and a float (type id 4) sent alone: the value is no netperf result, the stream is still well formed
    for id in [2u8, 8] {
        assert_eq!(serde_json::to_value(read(&gob_message(&[id, 0, 1])).unwrap()).unwrap(), serde_json::to_value(admin_types::NetperfNodeResult::default()).unwrap());
        assert_eq!(read(&gob_message(&[id, 0])).unwrap_err().to_string(), "unexpected EOF");
    }
    // an unsigned number that announces more than eight bytes
    assert_eq!(read(&gob_message(&[0x80])).unwrap_err().to_string(), "gob: encoded unsigned integer out of range");
}
