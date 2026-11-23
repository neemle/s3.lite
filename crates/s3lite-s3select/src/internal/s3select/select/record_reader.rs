use crate::prelude::Result;
use crate::internal::s3select::{csv, json, parquet, sql};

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

pub trait RecordReader: Send {
    // Read a record.
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>>;
    fn close(&mut self) -> Result<()>;
}

// recordReader adapters for the format packages (their Read/Close are inherent methods).
impl RecordReader for csv::Reader {
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        csv::Reader::read_into(self)
    }

    fn close(&mut self) -> Result<()> {
        csv::Reader::close(self)
    }
}

impl RecordReader for json::Reader {
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        json::Reader::read_into(self)
    }

    fn close(&mut self) -> Result<()> {
        json::Reader::close(self)
    }
}

impl RecordReader for json::PReader {
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        json::PReader::read_into(self)
    }

    fn close(&mut self) -> Result<()> {
        json::PReader::close(self)
    }
}

impl RecordReader for parquet::Reader {
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        parquet::Reader::read_into(self)
    }

    fn close(&mut self) -> Result<()> {
        parquet::Reader::close(self)
    }
}
