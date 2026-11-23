use crate::prelude::*;

// Reports how a step of a data movement went, with the number of bytes it moved.
pub type StopFn = Box<dyn Fn(i64, Option<&Error>) + Send + Sync>;
