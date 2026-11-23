use crate::pkg_misc::fut::Fut;

pub(super) type AsyncFn = Box<dyn FnOnce() -> Fut + Send>;
