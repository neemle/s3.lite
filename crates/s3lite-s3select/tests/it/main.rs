//! Integration tests of s3lite-s3select: public contract only (`s3lite_s3select::*`).
mod codecs_go;
mod csv_writer_quote;
mod contract;
mod e2e_go;
mod go_pkgdiff_time;
mod go_time_diff;
mod go_time_native;
mod go_zero_time_text;
mod gzip_extra_field;
mod panics;
mod request_diff;
mod s2_input;
mod sql_diff;
mod support;
