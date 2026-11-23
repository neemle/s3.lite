use std::sync::Arc;
use crate::jwt_v4::SigningMethod;

pub(super) type SigningMethodFn = Box<dyn Fn() -> Arc<dyn SigningMethod> + Send + Sync>;
