use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::signing_method_2::SigningMethod;

pub(super) type SigningMethodFn = Box<dyn Fn() -> Arc<dyn SigningMethod> + Send + Sync>;
