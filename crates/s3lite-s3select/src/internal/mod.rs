//! Go package `internal`: the s3select engine plus the consumed lower-crate modules under their old names.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub use s3lite_config::internal::config;
pub use s3lite_kernel::domain::kernel::bpool;
pub use s3lite_kernel::internal::ioutil;
pub mod s3select;

/// The two `internal/http` names the response framing uses (`http.ResponseWriter`, `http.Flush`).
pub(crate) mod http {
    pub use s3lite_gostd::vendor::net_http::ResponseWriter;

    /// Flush the ResponseWriter.
    pub fn Flush(w: &mut dyn ResponseWriter) {
        if let Some(f) = w.as_flusher() {
            f.Flush();
        }
    }
}
