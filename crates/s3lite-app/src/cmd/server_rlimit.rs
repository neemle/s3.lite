//! PORT OF go-src/cmd/server-rlimit.go (96 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use s3lite_api::internal::logger;
use s3lite_api::madmin::kernel;
use s3lite_api::pkg::sys;
use s3lite_api::domain::kernel::units;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

pub fn oldLinux() -> bool {
    let currentKernel = kernel::CurrentKernelVersion();

    if currentKernel == 0 {
        // We could not get any valid value return false
        return false;
    }

    // legacy linux indicator for printing warnings
    // about older Linux kernels and Go runtime.
    currentKernel < kernel::VersionFromRelease("4.0.0")
}

pub fn setMaxResources(ctx: &serverCtxt) -> Result<()> {
    // Set the Go runtime max threads threshold to 90% of kernel setting.
    //nolint:staticcheck // Linux implementations can fail; BSD stubs return a constant nil error.
    let sysMaxThreads = sys::GetMaxThreads();
    //nolint:staticcheck // Keep the shared cross-platform error handling.
    if let Ok(sysMaxThreads) = sysMaxThreads {
        let srvMaxThreads = (sysMaxThreads * 90) / 100;
        // Only set max threads if it is greater than the default one
        if srvMaxThreads > 10000 {
            // TODO(port): debug.SetMaxThreads(srvMaxThreads) has no Rust equivalent
        }
    }

    // Set open files limit to maximum.
    let (_, maxLimit) = sys::GetMaxOpenFileLimit()?;

    if maxLimit < 4096 && std::env::consts::OS != globalWindowsOSName {
        logger::Info(&format!("WARNING: maximum file descriptor limit {} is too low for production servers. At least 4096 is recommended. Fix with \"ulimit -n 4096\"",
            maxLimit), &[]);
    }

    sys::SetMaxOpenFileLimit(maxLimit, maxLimit)?;

    let (_, vssLimit) = sys::GetMaxMemoryLimit()?;

    if vssLimit > 0 && vssLimit < units::GIB as u64 {
        logger::Info(&format!("WARNING: maximum virtual memory limit ({}) is too small for 'go runtime', please consider setting `ulimit -v` to unlimited",
            units::ibytes(vssLimit)), &[]);
    }

    if ctx.MemLimit > 0 {
        // TODO(port): debug.SetMemoryLimit(int64(ctx.MemLimit)) has no Rust equivalent
    }

    // Do not use RLIMIT_AS as that is not useful and at times on systems < 4Gi
    // this can crash the Go runtime if the value is smaller refer
    // - https://github.com/golang/go/issues/38010
    // - https://github.com/golang/go/issues/43699
    // So do not add `sys.SetMaxMemoryLimit()` this is not useful for any practical purposes.
    Ok(())
}
