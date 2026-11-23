use crate::codec_helpers::FieldFn;

/// One entry of the field table of a generated map codec: the wire name, the bit that marks an `omitempty` field as seen
/// (0 for a field no clearing needs), and the decoder of the field.
pub struct FieldDecoder<T> {
    pub name: &'static str,
    pub bit: u32,
    pub decode: FieldFn<T>,
}
