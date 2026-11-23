
// GenericError - generic object layer error.
#[derive(Debug, Default, Clone)]
pub struct GenericError {
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub err: Option<s3lite_errkit::Shared>,
}

impl GenericError {

}
