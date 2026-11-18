//! The API statistics of a request (what `collectAPIStats` of the old chain kept): the requests in flight per API and per
//! bucket when the operation is known, the totals, the error counters and the bytes in and out when the response ended.
use s3lite_http::internal::http::ResponseStats;
use s3lite_services::cmd::AppState;
use s3lite_time::Timestamp;
use std::time::Duration;

/// What the request looked like when its response ended.
pub(crate) struct Ended {
    pub started: Timestamp,
    pub status: u16,
    pub ttfb: Duration,
    pub header_bytes: usize,
    pub in_bytes: u64,
    pub out_bytes: u64,
}

impl Ended {
    fn response_stats(&self) -> ResponseStats {
        ResponseStats::recorded(self.started, self.status, self.ttfb, self.header_bytes, self.out_bytes as usize)
    }
}

/// The operation is known: it counts as a request in flight (for its bucket too, when the bucket exists).
pub(crate) fn begin(state: &AppState, api: &str, stat_bucket: &str) {
    let tele = &state.tele;
    if !stat_bucket.is_empty() {
        tele.bucket_http_stats.update_http_stats(stat_bucket, api, None);
    }
    tele.http_stats.current_s3_requests.inc(api);
}

/// The response ended: the request is no longer in flight, the totals, errors and bytes are counted.
pub(crate) fn finish(state: &AppState, api: &str, stat_bucket: &str, ended: &Ended) {
    let tele = &state.tele;
    let stats = ended.response_stats();
    tele.http_stats.current_s3_requests.dec(api);
    tele.http_stats.update_stats(api, &stats);
    tele.conn_stats.inc_s3_input_bytes(ended.in_bytes as i64);
    tele.conn_stats.inc_s3_output_bytes(ended.out_bytes as i64);
    if !stat_bucket.is_empty() {
        tele.bucket_conn_stats.inc_s3_input_bytes(stat_bucket, ended.in_bytes as i64);
        tele.bucket_conn_stats.inc_s3_output_bytes(stat_bucket, ended.out_bytes as i64);
        tele.bucket_http_stats.update_http_stats(stat_bucket, api, Some(&stats));
    }
}
