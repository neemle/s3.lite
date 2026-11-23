use std::sync::Arc;

pub(super) type NoEtcd = Option<Arc<dyn s3lite_config::pkg::quick::ConfigStore>>;
