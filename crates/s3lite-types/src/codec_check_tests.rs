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

    for length in 0..bytes.len() {
        assert!(unmarshal(&mut T::default(), &bytes[..length]).is_err(), "{name}: a prefix of {length} bytes must not decode");
    }

    for (index, corrupted) in with_each_value_corrupted(&bytes).iter().enumerate() {
        assert!(unmarshal(&mut T::default(), corrupted).is_err(), "{name}: value {index} that is no msgpack value must not decode");
    }

    if let Some(with_unknown) = with_unknown_field(&bytes) {
        let mut unreadable = with_unknown.clone();
        *unreadable.last_mut().unwrap() = 0xc1;
        assert!(unmarshal(&mut T::default(), &unreadable).is_err(), "{name}: an unknown field that cannot be skipped must not decode");
        let mut skipped = T::default();
        assert!(unmarshal(&mut skipped, &with_unknown).unwrap().is_empty(), "{name}: an unknown field is skipped");
        assert_eq!(marshal(&skipped, Vec::new()).unwrap(), bytes, "{name}: the unknown field leaves no trace");
    }
}

/// `bytes` (a msgpack map or array) once per value of its top level: with that value replaced by `0xc1`, the byte that starts
/// no msgpack value, so that the reader of the value, whatever its type, has to refuse it. Empty for any other value.
fn with_each_value_corrupted(bytes: &[u8]) -> Vec<Vec<u8>> {
    let (count, mut rest, keyed) = match bytes.first() {
        Some(0x80..=0x8f | 0xde | 0xdf) => {
            let (count, rest) = s3lite_msgp::read_map_header_bytes(bytes).unwrap();
            (count, rest, true)
        }
        Some(0x90..=0x9f | 0xdc | 0xdd) => {
            let (count, rest) = s3lite_msgp::read_array_header_bytes(bytes).unwrap();
            (count, rest, false)
        }
        _ => return Vec::new(),
    };
    let mut corrupted = Vec::new();
    for _ in 0..count {
        if keyed {
            rest = s3lite_msgp::read_map_key_zc(rest).unwrap().1;
        }
        let value_start = bytes.len() - rest.len();
        rest = s3lite_msgp::skip(rest).unwrap();
        let value_end = bytes.len() - rest.len();
        let mut changed = bytes[..value_start].to_vec();
        changed.push(0xc1);
        changed.extend_from_slice(&bytes[value_end..]);
        corrupted.push(changed);
    }
    corrupted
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

macro_rules! codec {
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
