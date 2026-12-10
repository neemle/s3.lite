use super::*;

/// Writes through a writer into a sink and returns what the sink got.
fn written(options: Vec<s2::WriterOption>, pieces: &[&[u8]]) -> Vec<u8> {
    let sink = Sink::default();
    let mut writer = s2::new_writer(sink.clone(), options);
    for piece in pieces {
        assert_eq!(block_on(writer.write_from(piece)).unwrap(), piece.len());
    }
    block_on(writer.close()).unwrap();
    sink.bytes()
}

#[test]
fn writes_of_every_size_become_the_same_stream_content() {
    let plain = random_bytes(20_000, 4);
    let text = "a line of text that compresses\n".repeat(400).into_bytes();
    let options = || vec![s2::writer_block_size(4096)];
    // small pieces fit the buffer, one that does not fit fills it and continues, a large one skips the buffer
    let pieces: Vec<&[u8]> = vec![&plain[..3000], &plain[3000..6000], &plain[6000..6010], &plain[6010..]];
    assert_eq!(decode_sync(&written(options(), &pieces), vec![]).unwrap(), plain);
    assert_eq!(decode_sync(&written(options(), &[&plain[..]]), vec![]).unwrap(), plain);
    assert_eq!(decode_sync(&written(options(), &[&text[..], &text[..]]), vec![]).unwrap(), [text.clone(), text.clone()].concat());
    assert!(written(options(), &[]).is_empty(), "no data, no stream");
}

#[test]
fn copy_from_streams_a_source_and_reports_its_failure() {
    let plain = random_bytes(100_000, 5);
    let sink = Sink::default();
    let mut writer = s2::new_writer(sink.clone(), vec![]);
    let copied = block_on(writer.copy_from(&mut Source::new(&plain))).unwrap();
    block_on(writer.close()).unwrap();
    assert_eq!(copied, plain.len() as i64);
    assert_eq!(decode_sync(&sink.bytes(), vec![]).unwrap(), plain);
    let mut failing = s2::new_writer(Sink::default(), vec![]);
    assert_eq!(block_on(failing.copy_from(&mut Source::broken())).unwrap_err().to_string(), "source failed");
    // a sink that fails: the copy stops with its error
    let mut refusing = s2::new_writer(Sink::failing_after(0, false), vec![s2::writer_block_size(4096)]);
    assert_eq!(block_on(refusing.copy_from(&mut Source::new(&plain))).unwrap_err().to_string(), "sink failed");
}

#[test]
fn invalid_writer_options_are_reported_by_the_first_use() {
    let cases: Vec<(s2::WriterOption, &str)> = vec![
        (s2::writer_block_size(1024), "s2: block size too large. Must be <= 4MB and >=4KB"),
        (s2::writer_block_size((4 << 20) + 1), "s2: block size too large. Must be <= 4MB and >=4KB"),
        (s2::writer_concurrency(0), "concurrency must be at least 1"),
        (s2::writer_padding(0), "s2: padding must be at least 1"),
        (s2::writer_padding((4 << 20) + 1), "s2: padding must less than 4MB"),
    ];
    for (option, message) in cases {
        let mut writer = s2::new_writer(Sink::default(), vec![option]);
        assert_eq!(block_on(writer.write_from(b"x")).unwrap_err().to_string(), message);
        let (index, result) = block_on(writer.close_index());
        assert!(index.is_empty());
        assert_eq!(result.unwrap_err().to_string(), message);
        assert!(block_on(writer.close()).is_ok(), "closed already");
    }
}

#[test]
fn a_closed_writer_refuses_writes_and_closes_again_quietly() {
    let mut writer = s2::new_writer(Sink::default(), vec![s2::writer_concurrency(4), s2::writer_better_compression()]);
    block_on(writer.write_from(b"data")).unwrap();
    block_on(writer.close()).unwrap();
    assert_eq!(block_on(writer.write_from(b"more")).unwrap_err().to_string(), "s2: Writer is closed");
    block_on(writer.close()).unwrap();
    assert!(block_on(writer.close_index()).1.is_ok());
}

#[test]
fn a_failing_sink_fails_the_write_and_the_close() {
    // the very first write (the stream header) is refused
    let mut writer = s2::new_writer(Sink::failing_after(0, true), vec![s2::writer_block_size(4096)]);
    block_on(writer.write_from(b"buffered")).unwrap();
    let (index, result) = block_on(writer.close_index());
    assert!(index.is_empty());
    assert_eq!(result.unwrap_err().to_string(), "short write");
    // a failure in the middle of a large write
    let mut writer = s2::new_writer(Sink::failing_after(1, false), vec![s2::writer_block_size(4096)]);
    assert_eq!(block_on(writer.write_from(&random_bytes(20_000, 6))).unwrap_err().to_string(), "sink failed");
    // a failure while the buffer is written out as a block
    let mut writer = s2::new_writer(Sink::failing_after(1, false), vec![s2::writer_block_size(4096)]);
    block_on(writer.write_from(&random_bytes(3000, 7))).unwrap();
    assert_eq!(block_on(writer.write_from(&random_bytes(3000, 8))).unwrap_err().to_string(), "sink failed");
    // the padding is the last write: the index is kept even though the close fails
    let mut writer = s2::new_writer(Sink::failing_after(2, false), vec![s2::writer_padding(256)]);
    block_on(writer.write_from(b"padded")).unwrap();
    let (index, result) = block_on(writer.close_index());
    assert!(!index.is_empty());
    assert_eq!(result.unwrap_err().to_string(), "sink failed");
}

#[test]
fn padding_fills_the_stream_to_a_multiple_even_for_a_few_missing_bytes() {
    // header 10 + chunk header 4 + crc 4 + data: 235 bytes of data leaves 3 bytes to the multiple, which cannot hold
    // a padding chunk header: one more multiple is added; 238 bytes end exactly on the multiple
    for (length, expected_size) in [(235usize, 512usize), (238, 256), (100, 256)] {
        let data = random_bytes(length, 9);
        let stream = written(vec![s2::writer_padding(256), s2::writer_padding_seed(1)], &[&data[..]]);
        assert_eq!(stream.len(), expected_size, "{length} bytes of data");
        assert_eq!(decode_sync(&stream, vec![]).unwrap(), data);
        let same_seed = written(vec![s2::writer_padding(256), s2::writer_padding_seed(1)], &[&data[..]]);
        assert_eq!(stream, same_seed, "the seed fixes the padding bytes");
    }
    // a padding of 1 is no padding
    let unpadded = written(vec![s2::writer_padding(1)], &[&b"x"[..]]);
    assert_eq!(unpadded.len(), 10 + 4 + 4 + 1);
}
