use std::sync::Arc;
use anyhow::Error;
use std::collections::HashMap;

pub type IlmTrace = Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>;
