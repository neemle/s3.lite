use s3lite_kernel::domain::kernel::vendor_ident::Ident;

// Copyright (c) 2015-2023 MinIO, Inc.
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

// RoutePath is the remote path to connect to.
pub static ROUTE_PATH: Ident = Ident::path("/grid/v1");

/// The part of the two grid paths before the version.
pub static ROUTE_PREFIX: Ident = Ident::path("/grid/");

// RouteLockPath is the remote lock path to connect to.
pub static ROUTE_LOCK_PATH: Ident = Ident::path("/grid/lock/v1");
