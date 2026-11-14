//! PORT OF go-src/internal/init/init_darwin_amd64.go (36 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Go: func init() -- build tag darwin && amd64; runs automatically at program start.
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub fn init() {
    // All s3.lite operations must be under UTC.
    unsafe { std::env::set_var("TZ", "UTC") };

    // Temporary workaround for
    // https://github.com/golang/go/issues/49233
    // Keep until upstream has been fixed.
    // TODO(port): cpuid.CPU.Disable(cpuid.AVX512F, cpuid.AVX512BW, cpuid.AVX512CD, cpuid.AVX512DQ,
    //   cpuid.AVX512ER, cpuid.AVX512FP16, cpuid.AVX512IFMA, cpuid.AVX512PF, cpuid.AVX512VBMI,
    //   cpuid.AVX512VBMI2, cpuid.AVX512VL, cpuid.AVX512VNNI, cpuid.AVX512VP2INTERSECT, cpuid.AVX512VPOPCNTDQ)
    // (klauspost/cpuid feature disabling has no Rust equivalent; Rust std does not use Go's cpuid.)
}
