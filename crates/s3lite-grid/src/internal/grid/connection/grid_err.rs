use crate::prelude::{Error, Result};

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

// ---------------------------------------------------------------------------
// Rust-side helpers replacing third party / stdlib Go pieces used by this file
// ---------------------------------------------------------------------------

// anything that may or may not hold an error (Go: a possibly nil `error`).
pub trait GridErr {
    fn as_err(&self) -> Option<&Error>;
}

impl GridErr for Error {
    fn as_err(&self) -> Option<&Error> {
        Some(self)
    }
}

impl GridErr for Option<Error> {
    fn as_err(&self) -> Option<&Error> {
        self.as_ref()
    }
}

impl<T> GridErr for Result<T> {
    fn as_err(&self) -> Option<&Error> {
        self.as_ref().err()
    }
}

impl<T: GridErr + ?Sized> GridErr for &T {
    fn as_err(&self) -> Option<&Error> {
        (**self).as_err()
    }
}
