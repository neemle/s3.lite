
#[derive(Clone)]
pub struct PoolErrs {
    pub index: usize,
    pub err: Option<s3lite_errkit::Shared>,
}
