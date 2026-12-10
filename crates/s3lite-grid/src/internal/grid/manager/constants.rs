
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
pub const ROUTE_PATH: &str = "/s3lite/grid/v1";

/// The part of the two grid paths before the version.
pub const ROUTE_PREFIX: &str = "/s3lite/grid/";

// RouteLockPath is the remote lock path to connect to.
pub const ROUTE_LOCK_PATH: &str = "/s3lite/grid/lock/v1";
