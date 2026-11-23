
// (The S2 stream aliases and constructors of the persisted listings moved with cmd/metacache-stream.go to s3lite-metacache.)

// The compressed stream of `newS2CompressStream`: the read half of the pipe plus the way to close it from elsewhere.
pub struct S2Compressed {
    pub reader: s3lite_rt::io::PipeReader,
    pub pipe: s3lite_rt::io::PipeHandle,
    pub index: Box<dyn FnMut() -> Vec<u8> + Send>,
}
