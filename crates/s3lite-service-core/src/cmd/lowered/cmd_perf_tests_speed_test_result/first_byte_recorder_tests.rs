use super::*;

struct Failing;

impl Read for Failing {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("broken"))
    }
}

fn recorder(source: impl Read + Send + 'static) -> FirstByteRecorder {
    FirstByteRecorder { first_byte: None, source: Box::new(source) }
}

#[test]
fn the_time_of_the_first_byte_is_taken_when_a_byte_is_read_and_not_when_nothing_is() {
    let mut reader = recorder(std::io::Cursor::new(b"abc".to_vec()));
    assert_eq!(reader.read(&mut []).unwrap(), 0, "a read of nothing reads nothing");
    assert!(reader.first_byte.is_none());
    let mut buffer = [0u8; 8];
    assert_eq!(reader.read(&mut buffer).unwrap(), 1, "the first read takes one byte");
    let first = reader.first_byte.expect("the first byte was seen");
    assert_eq!(reader.read(&mut buffer).unwrap(), 2, "the rest is read as asked");
    assert_eq!(reader.first_byte, Some(first), "the time of the first byte stays");

    let mut empty = recorder(std::io::empty());
    assert_eq!(empty.read(&mut buffer).unwrap(), 0);
    assert!(empty.first_byte.is_none(), "an end of the data is no first byte");
    let mut failing = recorder(Failing);
    assert!(failing.read(&mut buffer).is_err());
    assert!(failing.first_byte.is_none());
}
