use crate::prelude::Result;
use std::sync::Arc;

// -------------------------------------------------------------------------------------------
// Certificate
// -------------------------------------------------------------------------------------------

/// LoadX509KeyPairFunc - provides a type for custom cert loader functions.
pub(crate) type LoadX509KeyPairFunc<T> = Arc<dyn Fn(&str, &str) -> Result<T> + Send + Sync>;
