use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::grid::manager::HttpRequest;

pub type AuthReqFn = Arc<dyn Fn(&HttpRequest) -> Result<()> + Send + Sync>;
