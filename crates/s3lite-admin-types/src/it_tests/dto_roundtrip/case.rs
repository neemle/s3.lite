
pub(super) type Case = (&'static str, fn() -> Result<usize, String>);
