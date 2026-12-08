use super::{new_decoder, new_encoder};
use crate::admin_types::{DrivePerf, DriveSpeedTestResult, NetperfNodeResult, ReplicationMRF, SiteNetPerfNodeResult};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::time::Duration;

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(sample: T) {
    let mut bytes = Vec::new();
    new_encoder(&mut bytes).encode_value(&sample).unwrap();
    assert_eq!(new_decoder(bytes.as_slice()).decode_value::<T>().unwrap(), sample);
}

#[test]
fn drive_and_network_speed_results_preserve_unsigned_rates_and_nested_reports() {
    let drive = DrivePerf {
        path: "/drive/archive".into(), read_throughput: 1 << 42, write_throughput: 1 << 39,
        error: "drive busy".into(),
    };
    round_trip(DriveSpeedTestResult {
        drive_perf: vec![drive, DrivePerf::default()], endpoint: "http://archive.example:9000".into(),
        version: "2026-12".into(), error: "drive test incomplete".into(),
    });
    round_trip(NetperfNodeResult { endpoint: "http://peer.example:9000".into(), tx: 1 << 35, rx: 4097, error: String::new() });
    round_trip(SiteNetPerfNodeResult {
        endpoint: "https://archive.example".into(), tx: 8192, rx: 0, total_conn: 2,
        tx_total_duration: Duration::from_nanos(9001), rx_total_duration: Duration::ZERO, error: "peer ended test".into(),
    });
}

#[test]
fn profiling_gob_preserves_non_utf8_bytes_and_the_mrf_stream_reuses_its_schema() {
    round_trip(HashMap::from([("main.cpu".to_string(), vec![0u8, 255, 128]), ("heap".into(), Vec::new())]));
    let first = ReplicationMRF {
        bucket: "replicated".into(), object: "monthly/report".into(), version_id: "revision-3".into(), retry_count: 129,
        ..Default::default()
    };
    let second = ReplicationMRF { node_name: "archive-node".into(), err: "remote timeout".into(), ..first.clone() };
    let mut bytes = Vec::new();
    let mut encoder = new_encoder(&mut bytes);
    encoder.encode_value(&first).unwrap();
    encoder.encode_value(&second).unwrap();
    let mut decoder = new_decoder(bytes.as_slice());
    assert_eq!(decoder.decode_value::<ReplicationMRF>().unwrap(), first);
    assert_eq!(decoder.decode_value::<ReplicationMRF>().unwrap(), second);
    assert_eq!(decoder.decode_value::<ReplicationMRF>().unwrap_err().to_string(), "EOF");
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct InternalReport {
    name: String,
    objects: u64,
}

#[test]
fn types_outside_the_reference_schema_use_length_prefixed_named_messagepack() {
    let mut bytes = Vec::new();
    let sample = InternalReport { name: "archive".into(), objects: 120 };
    new_encoder(&mut bytes).encode_value(&sample).unwrap();
    let prefix = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    assert_eq!(prefix, bytes.len() - 4);
    let fields = rmp_serde::from_slice::<serde_json::Value>(&bytes[4..]).unwrap();
    assert_eq!(fields, serde_json::json!({"name": "archive", "objects": 120}));
    assert_eq!(new_decoder(bytes.as_slice()).decode_value::<InternalReport>().unwrap(), sample);

    let error = new_encoder(Vec::new()).with_max_frame(prefix - 1).encode_value(&sample).unwrap_err();
    assert_eq!(error.to_string(), "gob: encoded message too large");
    let error = new_decoder(bytes.as_slice()).with_max_frame(prefix - 1).decode_value::<InternalReport>().unwrap_err();
    assert_eq!(error.to_string(), "gob: message too large");
}

#[test]
fn framed_decoding_distinguishes_clean_eof_partial_headers_partial_bodies_and_bad_messagepack() {
    for (bytes, text) in [
        (&[][..], "EOF"), (&[0, 0, 0][..], "unexpected EOF"), (&[0, 0, 0, 2, 0x80][..], "unexpected EOF"),
    ] {
        assert_eq!(new_decoder(bytes).decode_value::<InternalReport>().unwrap_err().to_string(), text);
    }
    let bad_field = [0, 0, 0, 1, 0x80];
    let error = new_decoder(&bad_field[..]).decode_value::<InternalReport>().unwrap_err();
    assert!(error.to_string().starts_with("gob: decode:"));
}

struct ClosedOutput;

impl Write for ClosedOutput {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct BodyReadError;

impl Read for BodyReadError {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::ConnectionReset.into())
    }
}

#[test]
fn local_io_errors_are_preserved_when_writing_and_reading_messagepack_frames() {
    let write_error = new_encoder(ClosedOutput).encode_value(&"stored data").unwrap_err();
    assert_eq!(write_error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::BrokenPipe);
    let mut read = (&[0, 0, 0, 5][..]).chain(BodyReadError);
    let read_error = new_decoder(&mut read).decode_value::<String>().unwrap_err();
    assert_eq!(read_error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
    let mut read = (&[0, 0][..]).chain(BodyReadError);
    let header_error = new_decoder(&mut read).decode_value::<InternalReport>().unwrap_err();
    assert_eq!(header_error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
}

#[test]
fn a_report_that_fails_to_serialize_writes_no_partial_messagepack_frame() {
    struct UnavailableReport;

    impl Serialize for UnavailableReport {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("report export failed"))
        }
    }

    let mut output = Vec::new();
    let error = new_encoder(&mut output).encode_value(&UnavailableReport).unwrap_err();
    assert_eq!(error.to_string(), "gob: encode: report export failed");
    assert!(output.is_empty());
}
