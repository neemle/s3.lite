//! PORT OF go-src/cmd/erasure-encode.go (110 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;
use crate::vendor::fmt;
use crate::vendor::io;

// Writes to multiple writers
pub struct multiWriter {
    pub writers: Vec<Option<Box<dyn io::Writer>>>,
    pub writeQuorum: i64,
    pub errs: Vec<Option<Error>>,
}

impl multiWriter {
    // Write writes data to writers.
    pub async fn Write(&mut self, ctx: &Context, blocks: &[Vec<u8>]) -> Result<()> {
        for i in 0..self.writers.len() {
            if self.errs[i].is_some() {
                continue;
            }
            if self.writers[i].is_none() {
                self.errs[i] = Some(errDiskNotFound.clone().into());
                continue;
            }
            let res = self.writers[i].as_mut().unwrap().Write(&blocks[i]).await;
            match res {
                Ok(n) => {
                    self.errs[i] = None;
                    if n != blocks[i].len() {
                        self.errs[i] = Some(io::ErrShortWrite.clone().into());
                        self.writers[i] = None;
                    }
                }
                Err(e) => {
                    self.errs[i] = Some(e);
                    self.writers[i] = None;
                }
            }
        }

        // If nilCount >= p.writeQuorum, we return nil. This is because HealFile() uses
        // CreateFile with p.writeQuorum=1 to accommodate healing of single disk.
        // i.e if we do no return here in such a case, reduceWriteQuorumErrs() would
        // return a quorum error to HealFile().
        let nilCount = countErrs(&self.errs, None) as i64;
        if nilCount >= self.writeQuorum {
            return Ok(());
        }

        let writeErr = reduceWriteQuorumErrs(ctx, &self.errs, &objectOpIgnoredErrs, self.writeQuorum);
        Err(anyhow!("{} (offline-disks={}/{})", writeErr.map(|e| e.to_string()).unwrap_or_default(), countErrs(&self.errs, Some(&anyhow::Error::from(errDiskNotFound))), self.writers.len()))
    }
}

impl Erasure {
    // Encode reads from the reader, erasure-encodes the data and writes to the writers.
    pub async fn Encode(&self, ctx: &Context, src: &mut dyn io::Reader, writers: &mut Vec<Option<Box<dyn io::Writer>>>, buf: &mut [u8], quorum: i64) -> Result<i64> {
        let mut total_: i64 = 0;
        let nw = writers.len();
        let mut writer = multiWriter {
            writers: std::mem::take(writers),
            writeQuorum: quorum,
            errs: (0..nw).map(|_| None).collect(),
        };

        loop {
            let (n, err) = io::ReadFullTuple(src, buf).await;
            if let Some(err) = &err {
                if !IsErrIgnored(err, &[&*io::EOF, &*io::ErrUnexpectedEOF]) {
                    *writers = std::mem::take(&mut writer.writers);
                    return Err(OwnedErr(&err));
                }
            }

            let eof = match &err {
                Some(err) => errors::Is(err, &*io::EOF) || errors::Is(err, &*io::ErrUnexpectedEOF),
                None => false,
            };
            if n == 0 && total_ != 0 {
                // Reached EOF, nothing more to be done.
                break;
            }

            // We take care of the situation where if n == 0 and total_ == 0 by creating empty data and parity files.
            let blocks = match self.EncodeData(ctx, &buf[..n]) {
                Ok(b) => b,
                Err(e) => {
                    *writers = std::mem::take(&mut writer.writers);
                    return Err(e);
                }
            };

            if let Err(e) = writer.Write(ctx, &blocks).await {
                *writers = std::mem::take(&mut writer.writers); // writers slice is shared with the caller in Go
                return Err(e);
            }

            total_ += n as i64;
            if eof {
                break;
            }
        }
        *writers = std::mem::take(&mut writer.writers);
        Ok(total_)
    }
}
