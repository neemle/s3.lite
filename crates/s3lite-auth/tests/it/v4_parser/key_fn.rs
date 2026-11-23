use s3lite_auth::jwt_v4::Token;

pub(super) type KeyFn = Box<dyn Fn(&Token) -> anyhow::Result<Vec<u8>>>;
