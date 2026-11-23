use crate::vendor::csvparser as csv;
use std::sync::Arc;

/// Builds a configured csv parser for one block of input.
pub(crate) type NewCsvReader = Arc<dyn Fn(Vec<u8>) -> csv::Reader + Send + Sync>;
