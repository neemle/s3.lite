use std::sync::Arc;
use anyhow::Error;
use std::collections::HashMap;

pub(crate) type IlmTraceFn = Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>;
