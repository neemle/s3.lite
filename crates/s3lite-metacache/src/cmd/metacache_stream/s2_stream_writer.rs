use s3lite_s2 as s2;

// S2 streams outside object data (persisted listings / metacache streams, cmd/metacache-stream.go) go
// through the same codec; these aliases and constructors keep vendor::s2 referenced from one place.
pub(crate) type S2StreamWriter = s2::Writer;
