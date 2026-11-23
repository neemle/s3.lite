use super::STORAGE_METRIC_NAMES;

pub(crate) const STORAGE_METRIC_COUNT: usize = STORAGE_METRIC_NAMES.len();

/// The content of the file the health checks of a drive write, read back and delete (the last byte tells a short
/// read from a complete one).
pub(super) const TO_WRITE: [u8; 2049] = {
    let mut content = [0u8; 2049];
    content[2048] = 42;
    content
};
