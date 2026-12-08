
// the states of the string scanner (the reference's scan / scan_esc / scan_u labels)
pub(super) enum StringState {
    Scan,
    ScanEsc,
    ScanU,
    Done,
}
