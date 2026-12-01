use super::*;

#[test]
fn the_system_reader_fills_the_whole_buffer_it_is_given() {
    let mut first = [0u8; 32];
    let mut second = [0u8; 32];
    let mut reader = RandReader;
    assert_eq!(reader.read(&mut first).unwrap(), 32, "the random source is expected to satisfy the read in one call");
    assert_eq!(reader.read(&mut second).unwrap(), 32);
    assert_ne!(first, second, "two reads of the same reader must not hand out the same bytes");
}
