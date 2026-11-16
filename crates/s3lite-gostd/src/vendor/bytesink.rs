//! The destination of the gob and json encoders: any `std::io::Write` or an `http.ResponseWriter` (goes with them).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub trait ByteSink {
    fn sink_write(&mut self, p: &[u8]) -> Result<()>;
}

impl<W: std::io::Write + ?Sized> ByteSink for W {
    fn sink_write(&mut self, p: &[u8]) -> Result<()> {
        self.write_all(p)?;
        Ok(())
    }
}

impl<'a, 'b> ByteSink for &'a mut (dyn crate::vendor::net_http::ResponseWriter + 'b) {
    fn sink_write(&mut self, p: &[u8]) -> Result<()> {
        let mut off = 0;
        while off < p.len() {
            let n = (**self).Write(&p[off..])?;
            if n == 0 {
                return Err(anyhow!("short write"));
            }
            off += n;
        }
        Ok(())
    }
}
