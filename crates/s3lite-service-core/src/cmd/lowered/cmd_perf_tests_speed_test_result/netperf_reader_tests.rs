use super::*;

#[test]
fn the_reader_gives_random_data_and_counts_it_until_its_end_is_signaled() {
    let reader = NetperfReader::random();
    let mut buffer = vec![0u8; 1000];
    assert_eq!(NetperfReader::read_into(&reader, &mut buffer).unwrap(), 1000);
    let mut small = &*reader;
    assert_eq!(std::io::Read::read(&mut small, &mut buffer[..10]).unwrap(), 10, "the reader of the shared handle reads too");
    let mut large = vec![0u8; 1 << 20];
    assert_eq!(NetperfReader::read_into(&reader, &mut large).unwrap(), 128 * 1024, "one buffer at most");
    assert_eq!(reader.bytes_sent.load(Ordering::SeqCst), 1000 + 10 + 128 * 1024);
    reader.eof.cancel();
    assert_eq!(NetperfReader::read_into(&reader, &mut buffer).unwrap(), 0);
}
