use crate::prelude::*;

// The final outcome of the stream: the error it ends with, none when it simply stops.
pub(super) struct Finished(pub(super) Option<Error>);
