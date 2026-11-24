
pub(super) type Blocking = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;
