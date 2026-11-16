//! The `s3lite` binary: the whole composition root lives in the `s3lite-app` crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

fn main() {
    s3lite_app::main();
}
