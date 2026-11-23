use crate::prelude::Error;

/// The metric of a call reports its size and its error when the call ends.
pub(crate) type DoneFunc<'a> = Box<dyn FnOnce(i64, Option<&Error>) + Send + Sync + 'a>;
