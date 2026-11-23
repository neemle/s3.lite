use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;
use crate::common::{args, args_cv, cv, invalid, statement};

pub(super) const GET_IN_B: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#;
