use crate::internal::kms::conn::{Conn, DEK, Type};
use crate::internal::kms::context::Context;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::internal::kms::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use crate::internal::admin_types;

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

 // kms::Error (shadows prelude::Error)





 // TODO(port): kms-go/kms


// NOTE: context.Context parameters are dropped (see PORTING.md).

// ListRequest is a structure containing fields
// and options for listing keys.
#[derive(Debug, Clone, Default)]
pub struct ListRequest {
    // Prefix is an optional prefix for filtering names.
    // A list operation only returns elements that match
    // this prefix.
    // An empty prefix matches any value.
    pub prefix: String,

    // ContinueAt is the name of the element from where
    // a listing should continue. It allows paginated
    // listings.
    pub continue_at: String,

    // Limit limits the number of elements returned by
    // a single list operation. If <= 0, a reasonable
    // limit is selected automatically.
    pub limit: i64,
}
