//! The stand-ins of the bytes that are not UTF-8 and how they are written back.
use super::rawbytes::{byte_char, bytes_to_string, char_byte, restore, stand_ins_to_replacement};

#[test]
fn bytes_that_are_not_text_have_stand_ins_and_come_back() {
    let bytes = b"a\xffb\x80c\xf4";
    let text = bytes_to_string(bytes);
    assert_eq!(text, format!("a{}b{}c{}", byte_char(0xff), byte_char(0x80), byte_char(0xf4)));
    assert_eq!(restore(text.as_bytes()), Some(bytes.to_vec()));
    assert_eq!(stand_ins_to_replacement(&text), "a\u{fffd}b\u{fffd}c\u{fffd}");
    assert_eq!(char_byte(byte_char(0xff)), Some(0xff));
    assert_eq!(char_byte('x'), None);
    assert_eq!(char_byte('\u{10ff7f}'), None);
}

#[test]
fn bytes_that_look_like_a_stand_in_are_left() {
    // no 0xF4 at all, a lone one at the end, the start of a stand-in that is cut, and the others of the last plane
    for bytes in [&b"abc"[..], b"\xf4", b"x\xf4", b"\xf4\x8f\xbe", b"\xf4\x80\x80\x80", b"\xf4\x8f\xbc\x80", b"\xf4\x90\x80\x80x"] {
        assert_eq!(restore(bytes), None, "{bytes:?}");
    }
    assert_eq!(restore("\u{10ff00}\u{10ff7f}".as_bytes()), None);
    assert_eq!(restore("\u{10ff80}\u{10ff00}".as_bytes()), Some(b"\x80\xf4\x8f\xbc\x80".to_vec()));
}
