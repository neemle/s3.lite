use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_reader::run_cleanups;

/// The cleanup functions of a reader that is being built: they run when the building fails, and go to the reader when it
/// succeeds.
pub struct Cleanups(pub(super) Vec<Box<dyn FnOnce() + Send>>);

impl Cleanups {
    pub fn release(mut self) -> Vec<Box<dyn FnOnce() + Send>> {
        std::mem::take(&mut self.0)
    }
}

impl Drop for Cleanups {
    fn drop(&mut self) {
        run_cleanups(std::mem::take(&mut self.0));
    }
}
