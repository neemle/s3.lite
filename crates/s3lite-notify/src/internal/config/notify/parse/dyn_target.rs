use std::sync::Arc;
use crate::internal::event;

pub(super) type DynTarget = Arc<dyn event::Target>;
