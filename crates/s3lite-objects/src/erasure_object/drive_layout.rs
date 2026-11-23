
// How many data and parity drives an object is spread over and how many writes must succeed.
pub(super) struct DriveLayout {
    pub(super) data_drives: isize,
    pub(super) parity_drives: isize,
    pub(super) write_quorum: isize,
}
