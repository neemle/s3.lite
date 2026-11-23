use crate::prelude::*;

#[derive(Debug, Clone, Default)]
pub struct ProxyResult {
    pub proxy: bool,
    pub err: Option<Arc<Error>>,
}
