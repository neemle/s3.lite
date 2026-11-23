
// Writes the payload length into the frame header `bts`; returns the header size so far.
#[inline]
pub(super) fn encode_frame_length(bytes: &mut [u8], length: i64) -> usize {
    const LEN7: i64 = 125;
    const LEN16: i64 = u16::MAX as i64;

    if length <= LEN7 {
        bytes[1] = length as u8;
        2
    } else if length <= LEN16 {
        bytes[1] = 126;
        bytes[2..4].copy_from_slice(&(length as u16).to_be_bytes());
        4
    } else {
        bytes[1] = 127;
        bytes[2..10].copy_from_slice(&(length as u64).to_be_bytes());
        10
    }
}
