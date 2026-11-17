//! The `s3lite` binary: the whole composition root lives in the `s3lite-app` crate.
#![warn(unused_must_use)]

fn main() {
    s3lite_app::main();
}
