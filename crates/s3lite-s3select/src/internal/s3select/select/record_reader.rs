use serde::de::Error as _;
use parking_lot::Mutex as PMutex;
use crate::internal::s3select::errors::{
    GoPanic, as_select_error, err_invalid_compression, err_invalid_compression_format,
    err_invalid_data_source, err_invalid_expression_type, err_invalid_request_parameter,
    err_invalid_scan_range_parameter, err_malformed_xml, err_missing_required_parameter,
    err_object_serialization_conflict,
};
use crate::internal::s3select::message::{BytesBuffer, MessageWriter, ProgressSource, new_message_writer};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use std::sync::{Arc, LazyLock};
use crate::internal::{ResponseSink, bpool, config};
use crate::internal::s3select::{csv, json, parquet, rawbytes, sql};
use crate::pkg::env;
use crate::internal::s3select::progress::{ProgressReader, ProgressReaderHandle, new_progress_reader};
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use crate::internal::s3select::comperr::CompErr;
use std::io::Read;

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
