use crate::BatchJobInfoRef;

unsafe impl Send for BatchJobInfoRef {}

unsafe impl Sync for BatchJobInfoRef {}
