use s3lite_policy::domain::policy as pol;
use serde_json::Value;
use s3lite_policy::domain::policy::condition;
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

pub(super) type Res = Result<(), String>;
