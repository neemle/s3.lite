//! GetObject: the object is opened with the conditions of the request checked inside the
//! object layer (`CheckPrecondFn`), the failure and success paths follow the old `getObjectHandler` step by step, the
//! body streams from a task that owns the reader.

#[cfg(test)]
mod tests;

mod gate;
mod open_proxy;
mod closing;
mod pipe_stream;

pub(crate) use open_proxy::get_object;

use gate::{Gate};
use open_proxy::{after_first_block};
use closing::{Closing};
use pipe_stream::{PipeStream};
