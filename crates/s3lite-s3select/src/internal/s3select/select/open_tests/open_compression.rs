use super::*;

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
    let empty_bzip2 = include_bytes!("../../../../../tests/fixtures/bzip2/empty.bz2");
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
    assert!(!super::super::read_closer::errors_is_compressor_err(
        &error,
        CompressionType::Gzip
    ));
}
