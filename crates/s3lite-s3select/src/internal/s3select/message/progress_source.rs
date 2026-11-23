
/// Where the writer reads the bytes scanned and processed so far (a function of the statistics of the object).
pub(crate) trait ProgressSource: Send + Sync {
    fn bytes(&self) -> (i64, i64);
}
