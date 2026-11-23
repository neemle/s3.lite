
// list all errors which can be ignored in object operations.
pub struct IgnoredErrsList(pub(super) Vec<&'static dyn s3lite_errkit::ErrMatch>);

impl std::ops::Deref for IgnoredErrsList {
    type Target = [&'static dyn s3lite_errkit::ErrMatch];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
