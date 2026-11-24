use std::sync::Arc;

pub(super) type NoEtcd = Option<Arc<dyn crate::pkg::quick::ConfigStore>>;
