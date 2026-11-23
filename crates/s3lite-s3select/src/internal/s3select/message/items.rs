use crate::internal::s3select::message::ProgressSource;

impl<F: Fn() -> (i64, i64) + Send + Sync> ProgressSource for F {
    fn bytes(&self) -> (i64, i64) {
        self()
    }
}
