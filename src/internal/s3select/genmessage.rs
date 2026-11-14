//! PORT OF go-src/internal/s3select/genmessage.go (184 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build ignore (generator helpers; kept for 1:1 parity)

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

/// fmt.Println([]byte) formatting: `[1 2 3]`
fn gen_println_bytes(b: &[u8]) {
    let s: Vec<String> = b.iter().map(|v| v.to_string()).collect();
    println!("[{}]", s.join(" "));
}

pub fn genRecordsHeader() {
    let mut buf: Vec<u8> = Vec::new();

    buf.push(13);
    buf.extend_from_slice(b":message-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"event");

    buf.push(13);
    buf.extend_from_slice(b":content-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 24]);
    buf.extend_from_slice(b"application/octet-stream");

    buf.push(11);
    buf.extend_from_slice(b":event-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 7]);
    buf.extend_from_slice(b"Records");

    gen_println_bytes(&buf);
}

// Continuation Message
// ====================
// Header specification
// --------------------
// Continuation messages contain two headers, as follows:
// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-cont.png
//
// Payload specification
// ---------------------
// Continuation messages have no payload.
pub fn genContinuationMessage() {
    let mut buf: Vec<u8> = Vec::new();

    buf.push(13);
    buf.extend_from_slice(b":message-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"event");

    buf.push(11);
    buf.extend_from_slice(b":event-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 4]);
    buf.extend_from_slice(b"Cont");

    let header = buf.clone();
    let headerLength = header.len();
    let payloadLength = 0;
    let totalLength = totalByteLength(headerLength, payloadLength);

    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&(totalLength as u32).to_be_bytes());
    buf.extend_from_slice(&(headerLength as u32).to_be_bytes());
    let prelude = buf.clone();
    buf.extend_from_slice(&crc32fast::hash(&prelude).to_be_bytes());
    buf.extend_from_slice(&header);
    let message = buf.clone();
    buf.extend_from_slice(&crc32fast::hash(&message).to_be_bytes());

    gen_println_bytes(&buf);
}

pub fn genProgressHeader() {
    let mut buf: Vec<u8> = Vec::new();

    buf.push(13);
    buf.extend_from_slice(b":message-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"event");

    buf.push(13);
    buf.extend_from_slice(b":content-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 8]);
    buf.extend_from_slice(b"text/xml");

    buf.push(11);
    buf.extend_from_slice(b":event-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 8]);
    buf.extend_from_slice(b"Progress");

    gen_println_bytes(&buf);
}

pub fn genStatsHeader() {
    let mut buf: Vec<u8> = Vec::new();

    buf.push(13);
    buf.extend_from_slice(b":message-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"event");

    buf.push(13);
    buf.extend_from_slice(b":content-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 8]);
    buf.extend_from_slice(b"text/xml");

    buf.push(11);
    buf.extend_from_slice(b":event-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"Stats");

    gen_println_bytes(&buf);
}

// End Message
// ===========
// Header specification
// --------------------
// End messages contain two headers, as follows:
// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-end.png
//
// Payload specification
// ---------------------
// End messages have no payload.
pub fn genEndMessage() {
    let mut buf: Vec<u8> = Vec::new();

    buf.push(13);
    buf.extend_from_slice(b":message-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 5]);
    buf.extend_from_slice(b"event");

    buf.push(11);
    buf.extend_from_slice(b":event-type");
    buf.push(7);
    buf.extend_from_slice(&[0, 3]);
    buf.extend_from_slice(b"End");

    let header = buf.clone();
    let headerLength = header.len();
    let payloadLength = 0;
    let totalLength = totalByteLength(headerLength, payloadLength);

    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&(totalLength as u32).to_be_bytes());
    buf.extend_from_slice(&(headerLength as u32).to_be_bytes());
    let prelude = buf.clone();
    buf.extend_from_slice(&crc32fast::hash(&prelude).to_be_bytes());
    buf.extend_from_slice(&header);
    let message = buf.clone();
    buf.extend_from_slice(&crc32fast::hash(&message).to_be_bytes());

    gen_println_bytes(&buf);
}
