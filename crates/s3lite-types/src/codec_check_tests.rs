//! The shared check of the msgp codec tests: every codec encodes, decodes to the same bytes, leaves what follows its
//! value, rejects every strict prefix of its encoding, and the map codecs skip fields they do not know.

/// Encodes `sample`, decodes it back and checks the behaviour every generated codec shares.
pub(crate) fn check_codec<T: Default>(
    name: &str,
    sample: &T,
    marshal: impl Fn(&T, Vec<u8>) -> anyhow::Result<Vec<u8>>,
    unmarshal: impl for<'a> Fn(&mut T, &'a [u8]) -> anyhow::Result<&'a [u8]>,
) {
    let bytes = marshal(sample, Vec::new()).unwrap();
    let appended = marshal(sample, vec![0xaa]).unwrap();
    assert_eq!((appended[0], &appended[1..]), (0xaa, &bytes[..]), "{name}: marshal appends to the buffer it is given");

    let mut decoded = T::default();
    assert!(unmarshal(&mut decoded, &bytes).unwrap().is_empty(), "{name}: the whole value is consumed");
    assert_eq!(marshal(&decoded, Vec::new()).unwrap(), bytes, "{name}: decode then encode gives the same bytes");

    let mut with_tail = bytes.clone();
    with_tail.push(0xc0);
    assert_eq!(unmarshal(&mut T::default(), &with_tail).unwrap(), &[0xc0], "{name}: what follows the value is returned");

    check_damage_is_refused(name, &bytes, &unmarshal);
    check_unknown_field(name, &bytes, &marshal, &unmarshal);
}

/// Every strict prefix of `bytes` and every copy with one value replaced by a byte that is no msgpack value must not decode.
fn check_damage_is_refused<T: Default>(name: &str, bytes: &[u8], unmarshal: &impl for<'a> Fn(&mut T, &'a [u8]) -> anyhow::Result<&'a [u8]>) {
    for length in 0..bytes.len() {
        assert!(unmarshal(&mut T::default(), &bytes[..length]).is_err(), "{name}: a prefix of {length} bytes must not decode");
    }

    for (index, corrupted) in with_each_value_corrupted(bytes).iter().enumerate() {
        assert!(unmarshal(&mut T::default(), corrupted).is_err(), "{name}: value {index} that is no msgpack value must not decode");
    }
}

/// A map codec skips a field it does not know (and leaves no trace of it), and refuses one that cannot be skipped or is cut.
fn check_unknown_field<T: Default>(
    name: &str,
    bytes: &[u8],
    marshal: &impl Fn(&T, Vec<u8>) -> anyhow::Result<Vec<u8>>,
    unmarshal: &impl for<'a> Fn(&mut T, &'a [u8]) -> anyhow::Result<&'a [u8]>,
) {
    let Some(with_unknown) = with_unknown_field(bytes) else { return };
    let mut unreadable = with_unknown.clone();
    *unreadable.last_mut().unwrap() = 0xc1;
    assert!(unmarshal(&mut T::default(), &unreadable).is_err(), "{name}: an unknown field that cannot be skipped must not decode");
    for length in bytes.len()..with_unknown.len() {
        assert!(unmarshal(&mut T::default(), &with_unknown[..length]).is_err(), "{name}: a cut unknown field must not decode ({length} bytes)");
    }
    let mut skipped = T::default();
    assert!(unmarshal(&mut skipped, &with_unknown).unwrap().is_empty(), "{name}: an unknown field is skipped");
    assert_eq!(marshal(&skipped, Vec::new()).unwrap(), bytes, "{name}: the unknown field leaves no trace");
}

/// `bytes` once per value of its msgpack tree (every key, every value, at every depth below the root): with that value
/// replaced by `0xc1`, the byte that starts no msgpack value, so that whatever reads it, whatever its type, has to refuse it.
fn with_each_value_corrupted(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut spans = Vec::new();
    collect_children(bytes, 0, &mut spans);
    spans
        .into_iter()
        .map(|(start, end)| {
            let mut changed = bytes[..start].to_vec();
            changed.push(0xc1);
            changed.extend_from_slice(&bytes[end..]);
            changed
        })
        .collect()
}

/// The byte spans of every value below the map or array that starts at `bytes[at]` (none for a scalar), and the offset
/// where that value ends.
fn collect_children(bytes: &[u8], at: usize, spans: &mut Vec<(usize, usize)>) -> usize {
    let rest = &bytes[at..];
    let (count, per_entry, after_header) = match rest[0] {
        0x80..=0x8f | 0xde | 0xdf => {
            let (count, after) = s3lite_msgp::read_map_header_bytes(rest).unwrap();
            (count, 2, after)
        }
        0x90..=0x9f | 0xdc | 0xdd => {
            let (count, after) = s3lite_msgp::read_array_header_bytes(rest).unwrap();
            (count, 1, after)
        }
        _ => return bytes.len() - s3lite_msgp::skip(rest).unwrap().len(),
    };
    let mut position = bytes.len() - after_header.len();
    for _ in 0..count * per_entry {
        let start = position;
        position = collect_children(bytes, start, spans);
        spans.push((start, position));
    }
    position
}

/// `bytes` (a msgpack map) with one more entry, `"zz": 1`, that no codec knows; `None` when `bytes` is not a map.
fn with_unknown_field(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut extended = bytes.to_vec();
    match bytes.first()? {
        header @ 0x80..=0x8e => extended[0] = header + 1,
        0xde => {
            let count = u16::from_be_bytes([bytes[1], bytes[2]]) + 1;
            extended[1..3].copy_from_slice(&count.to_be_bytes());
        }
        _ => return None,
    }
    extended.extend_from_slice(&[0xa2, b'z', b'z', 0x01]);
    Some(extended)
}

/// What an encoder returns: the bytes, or (for the codecs that can fail) a result holding them.
pub(crate) trait Encoded {
    fn into_result(self) -> anyhow::Result<Vec<u8>>;
}

impl Encoded for Vec<u8> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        Ok(self)
    }
}

impl Encoded for anyhow::Result<Vec<u8>> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        self
    }
}

/// A codec test; the form with `encode_msg` is for the scalar types, whose encoder cannot fail and has no `marshal_msg`.
macro_rules! codec {
    ($test:ident, $type:ty, $sample:expr, encode_msg) => {
        #[test]
        fn $test() {
            let sample: $type = $sample;
            $crate::codec_check_tests::check_codec(
                stringify!($type),
                &sample,
                |value: &$type, bytes| Ok(value.encode_msg(bytes)),
                |value: &mut $type, bytes| value.unmarshal_msg(bytes),
            );
        }
    };
    ($test:ident, $type:ty, $sample:expr) => {
        #[test]
        fn $test() {
            let sample: $type = $sample;
            $crate::codec_check_tests::check_codec(
                stringify!($type),
                &sample,
                |value: &$type, bytes| $crate::codec_check_tests::Encoded::into_result(value.marshal_msg(bytes)),
                |value: &mut $type, bytes| value.unmarshal_msg(bytes),
            );
        }
    };
}

pub(crate) use codec;
