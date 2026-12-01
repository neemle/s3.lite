use std::io::Write;
use std::sync::atomic::Ordering;

use flate2::{Compression, write::GzEncoder};
use serde_json::json;

use super::*;
use crate::internal::s3select::input_reader_tests::{input, next};
use crate::internal::s3select::{as_select_error, csv, json as json_records};

fn request(format: InputFormat, compression_type: CompressionType, scan_range: Option<ScanRangeArgs>) -> SelectRequest {
    SelectRequest::from_sub(SubS3Select {
        expression: "select * from s3object".into(),
        expression_type: "SQL".into(),
        scan_range,
        input: Some(InputSerialization {
            format,
            compression_type,
        }),
        output: Some(OutputSerialization {
            format: OutputFormat::Csv(csv::WriterArgs::default()),
        }),
        progress: RequestProgress { enabled: true },
    })
    .unwrap()
}

#[test]
fn csv_scan_range_opens_a_window_a_suffix_or_the_remainder() {
    for (start, end, expected) in [(Some(3), Some(5), "b2"), (None, Some(3), "c3"), (Some(6), None, "c3")] {
        let (source, closes) = input(b"a1\nb2\nc3\n");
        let request = request(
            InputFormat::Csv(csv::ReaderArgs::default()),
            CompressionType::None,
            Some(ScanRangeArgs { start, end }),
        );
        let mut opened = request.open(source).unwrap();
        assert_eq!(next(opened.record_reader.get_mut().as_mut()), json!({"_1":expected}));
        let error = opened.record_reader.get_mut().read_into().err().unwrap();
        assert!(s3lite_errkit::is_stream_end(&error));
        assert_eq!(opened.get_progress(), (3, 3));
        assert_eq!(opened.progress_func().unwrap().bytes(), (3, 3));
        opened.close().unwrap();
        opened.close().unwrap();
        assert_eq!(closes.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn json_input_uses_the_requested_record_layout() {
    for (content_type, object, expected) in [
        (
            json_records::JsonType::Document,
            br#"{"part":"a"} {"part":"b"}"#.as_slice(),
            "b",
        ),
        (
            json_records::JsonType::Lines,
            b"{\"part\":\"a\"}\n{\"part\":\"c\"}\n",
            "c",
        ),
    ] {
        let (source, closes) = input(object);
        let request = request(
            InputFormat::Json(json_records::ReaderArgs { content_type }),
            CompressionType::None,
            None,
        );
        let mut opened = request.open(source).unwrap();
        assert_eq!(next(opened.record_reader.get_mut().as_mut()), json!({"part":"a"}));
        assert_eq!(next(opened.record_reader.get_mut().as_mut()), json!({"part":expected}));
        opened.close().unwrap();
        opened.close().unwrap();
        assert_eq!(closes.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn opening_a_json_object_propagates_scan_range_seek_and_decompression_failures() {
    let format = || {
        InputFormat::Json(json_records::ReaderArgs {
            content_type: json_records::JsonType::Lines,
        })
    };
    for (end, expected) in [(u64::MAX, "End bigger than file"), (20, "invalid seek")] {
        let request = request(
            format(),
            CompressionType::None,
            Some(ScanRangeArgs {
                start: None,
                end: Some(end),
            }),
        );
        let (source, _) = input(b"{}\n");
        let error = request.open(source).err().unwrap();
        assert!(error.to_string().contains(expected), "{error:#}");
    }
    let request = request(format(), CompressionType::Gzip, None);
    let (source, closes) = input(b"text instead of gzip");
    let error = request.open(source).err().unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "InvalidCompressionFormat");
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn counting_compressed_input_distinguishes_bytes_read_from_bytes_decoded() {
    let bytes = b"catalog,quantity\n";
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    let compressed = encoder.finish().unwrap();
    let (source, closes) = input(&compressed);
    let request = request(InputFormat::Csv(Default::default()), CompressionType::Gzip, None);
    let mut opened = request.open(source).unwrap();
    assert_eq!(
        next(opened.record_reader.get_mut().as_mut()),
        json!({"_1":"catalog","_2":"quantity"})
    );
    let error = opened.record_reader.get_mut().read_into().err().unwrap();
    assert!(s3lite_errkit::is_stream_end(&error));
    assert_eq!(opened.get_progress(), (compressed.len() as i64, bytes.len() as i64));
    opened.close().unwrap();
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn bad_compression_and_bad_csv_close_the_object_that_could_not_be_opened() {
    for (format, input_bytes, expected_code) in [
        (
            CompressionType::Gzip,
            b"plain text instead of gzip".as_slice(),
            "InvalidCompressionFormat",
        ),
        (CompressionType::Gzip, b"\x1f\x8b\x08".as_slice(), "TruncatedInput"),
        (
            CompressionType::None,
            b"invalid \xff\n".as_slice(),
            "InvalidTextEncoding",
        ),
    ] {
        let (source, closes) = input(input_bytes);
        let request = request(InputFormat::Csv(Default::default()), format, None);
        let error = request.open(source).err().unwrap();
        assert_eq!(as_select_error(&error).unwrap().0, expected_code, "{error:#}");
        assert_eq!(closes.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn validated_requests_report_missing_formats_and_invalid_scan_ranges() {
    let sub = |start, end, input, output| SubS3Select {
        expression: "select * from s3object".into(),
        expression_type: "SQL".into(),
        scan_range: Some(ScanRangeArgs { start, end }),
        input,
        output,
        progress: RequestProgress { enabled: false },
    };
    let error = SelectRequest::from_sub(sub(Some(5), Some(2), None, None))
        .err()
        .unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "InvalidRequestParameter");
    assert!(format!("{error:#}").contains("Start cannot be after end"));

    let error = SelectRequest::from_sub(sub(Some(0), None, None, None)).err().unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "MissingRequiredParameter");
    assert!(format!("{error:#}").contains("InputSerialization must be provided"));

    let format = InputFormat::Csv(csv::ReaderArgs::default());
    let input = InputSerialization {
        format,
        compression_type: CompressionType::None,
    };
    let error = SelectRequest::from_sub(sub(Some(0), None, Some(input), None))
        .err()
        .unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "MissingRequiredParameter");
    assert!(format!("{error:#}").contains("OutputSerialization must be provided"));
}

#[test]
fn a_bounded_reader_continues_across_short_buffers_and_leaves_bytes_outside_its_window() {
    use crate::internal::ioutil::{IoCloser, IoReadCloser};
    use crate::internal::s3select::select::read_closer::new_limited_read_closer;
    use std::io::Read;

    struct Source(std::io::Cursor<&'static [u8]>);
    impl Read for Source {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buffer)
        }
    }
    impl IoCloser for Source {
        fn close(&mut self) -> crate::prelude::Result<()> {
            Ok(())
        }
    }

    let source: Box<dyn IoReadCloser + Send> = Box::new(Source(std::io::Cursor::new(b"abcdef")));
    let mut limited = new_limited_read_closer(source, 3);
    let mut first = [0; 2];
    limited.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"ab");
    let mut last = Vec::new();
    limited.read_to_end(&mut last).unwrap();
    assert_eq!(last, b"c");
    let mut remaining = Vec::new();
    limited.limited_reader.reader.read_to_end(&mut remaining).unwrap();
    assert_eq!(remaining, b"def");
}

#[test]
fn bounded_object_reads_and_request_decoding_propagate_source_failures() {
    use crate::internal::s3select::input_reader_tests::ObjectReadFailure;
    use crate::internal::s3select::select::read_closer::{new_limited_read_closer, new_s3_select};
    use std::io::{ErrorKind, Read};

    let mut bounded = new_limited_read_closer(Box::new(ObjectReadFailure), 3);
    assert_eq!(
        bounded.read(&mut [0; 4]).unwrap_err().kind(),
        ErrorKind::ConnectionReset
    );
    assert_eq!(bounded.limited_reader.n, 3);
    let error = new_s3_select(&mut ObjectReadFailure).err().unwrap();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        ErrorKind::ConnectionReset
    );
}

#[test]
fn malformed_xml_inside_a_parquet_input_keeps_the_xml_error() {
    use crate::internal::s3select::select::read_closer::new_s3_select;

    let xml = concat!(
        "<SelectRequest><Expression>select * from S3Object</Expression><ExpressionType>SQL</ExpressionType>",
        "<InputSerialization><Parquet><Unknown>&invalid;</Unknown></Parquet></InputSerialization>",
        "<OutputSerialization><JSON/></OutputSerialization></SelectRequest>",
    );
    let error = new_s3_select(&mut xml.as_bytes()).err().unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "MalformedXML");
    assert!(format!("{error:#}").contains("invalid"));
}

#[test]
fn scan_offsets_outside_the_signed_seek_range_return_a_validation_error() {
    for (range, detail) in [
        (ScanRange::From(u64::MAX), "Start after EOF"),
        (ScanRange::Suffix(u64::MAX), "End bigger than file"),
    ] {
        let error = range.start_len().unwrap_err();
        assert!(error.to_string().contains(detail), "{error:#}");
    }
}

#[test]
fn compression_classification_uses_the_codec_sentinels_and_preserves_source_failures() {
    use crate::internal::s3select::CompErr;
    use crate::internal::s3select::select::read_closer::errors_is_compressor_err;
    use std::io::ErrorKind;

    let checksum: crate::prelude::Error = CompErr::Checksum.into_io().into();
    assert!(errors_is_compressor_err(&checksum, CompressionType::Gzip));
    let short: crate::prelude::Error = CompErr::UnexpectedEof.into_io().into();
    assert!(!errors_is_compressor_err(&short, CompressionType::Gzip));

    let invalid = std::io::Error::from(ErrorKind::InvalidData).into();
    assert!(errors_is_compressor_err(&invalid, CompressionType::S2));
    assert!(!errors_is_compressor_err(&invalid, CompressionType::Bzip2));
    let disconnected = std::io::Error::from(ErrorKind::ConnectionReset).into();
    assert!(!errors_is_compressor_err(&disconnected, CompressionType::S2));
}

#[test]
fn compressed_progress_counts_the_input_frame_and_the_output_bytes_for_each_codec() {
    use crate::internal::s3select::codec_robustness_tests::{Lz4Options, lz4_frame};
    use crate::internal::s3select::progress::{ProgressReaderHandle, new_progress_reader};
    use std::io::Read;

    let text = b"sku,quantity\nC-3,14\n";
    let options = Lz4Options {
        independent: true,
        block_checksum: true,
        content_checksum: true,
        content_size: true,
    };
    let lz4 = lz4_frame(&options, &[(false, text.to_vec())], text);
    let zstd = zstd::stream::encode_all(text.as_slice(), 1).unwrap();
    let empty_bzip2 = include_bytes!("../../../../tests/fixtures/bzip2/empty.bz2");
    for (comp, bytes, expected) in [
        (CompressionType::Lz4, lz4.as_slice(), text.as_slice()),
        (CompressionType::Zstd, zstd.as_slice(), text.as_slice()),
        (CompressionType::Bzip2, empty_bzip2.as_slice(), b"".as_slice()),
    ] {
        let (source, _) = input(bytes);
        let progress = new_progress_reader(source, comp).unwrap();
        let mut decoded = Vec::new();
        ProgressReaderHandle(progress.clone())
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, expected, "{comp:?}");
        assert_eq!(progress.stats(), (bytes.len() as i64, expected.len() as i64));
    }
}

#[test]
fn a_gzip_checksum_failure_during_csv_header_read_is_reported_as_compression_error() {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(b"sku,quantity").unwrap();
    let mut compressed = encoder.finish().unwrap();
    let checksum_at = compressed.len() - 8;
    compressed[checksum_at] ^= 1;
    let (source, closes) = input(&compressed);
    let args = csv::ReaderArgs {
        file_header_info: csv::FileHeaderInfo::Use,
        ..Default::default()
    };
    let request = request(InputFormat::Csv(args), CompressionType::Gzip, None);
    let error = request
        .open(source)
        .err()
        .expect("the checksum is checked before the header can finish");
    assert_eq!(
        as_select_error(&error).unwrap().0,
        "InvalidCompressionFormat",
        "{error:#}"
    );
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn compression_does_not_reclassify_a_non_compression_csv_error() {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(b"sku,\xff\n").unwrap();
    let compressed = encoder.finish().unwrap();
    let (source, closes) = input(&compressed);
    let request = request(InputFormat::Csv(Default::default()), CompressionType::Gzip, None);
    let error = request.open(source).err().unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "InvalidTextEncoding", "{error:#}");
    assert_eq!(closes.load(Ordering::Relaxed), 1);
    assert!(!super::read_closer::errors_is_compressor_err(
        &error,
        CompressionType::Gzip
    ));
}
