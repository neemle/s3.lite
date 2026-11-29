use super::{NULL_BYTE, new_scanner};
use std::io::Cursor;

#[test]
fn once_a_fill_reaches_eof_the_scanner_stops_requesting_more_data() {
    let mut scanner = new_scanner(Box::new(Cursor::new(b"a")));
    assert_eq!(scanner.next(), b'a');
    assert!(scanner.fill_ready.recv().is_err());
    assert_eq!(scanner.remaining(), 0);

    let fills_requested = scanner.fills_requested;
    scanner.request_next_fill();
    assert_eq!(scanner.fills_requested, fills_requested);
    assert_eq!(scanner.next(), NULL_BYTE);
}
