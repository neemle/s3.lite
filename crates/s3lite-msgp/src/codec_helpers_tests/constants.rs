use crate as msgp;
use crate::codec_helpers_tests::sample::Sample;

pub(super) const SAMPLE_FIELDS: &[msgp::FieldDecoder<Sample>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: Sample::decode_name },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: Sample::decode_size },
    msgp::FieldDecoder { name: "Note", bit: 0x1, decode: Sample::decode_note },
];
