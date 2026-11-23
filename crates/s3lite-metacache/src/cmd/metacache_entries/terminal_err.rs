use crate::prelude::Result;

// TerminalErr reports the terminal error of the input stream with the given index.
pub(super) type TerminalErr<'a> = &'a (dyn Fn(usize) -> Result<()> + Send + Sync);
