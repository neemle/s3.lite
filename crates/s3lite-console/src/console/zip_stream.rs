//! Streaming ZIP writer (deflate, data descriptors) for `download-multiple`: entries are written chunk by chunk
//! without knowing their size in advance. Entries up to 4 GiB each (no ZIP64).
use bytes::Bytes;
use flate2::{Compress, Compression, FlushCompress};

struct Done {
    name: String,
    crc: u32,
    csize: u32,
    size: u32,
    offset: u32,
}

/// ZipWriter produces the bytes of a ZIP archive in order; the caller forwards every returned chunk.
pub struct ZipWriter {
    out_pos: u64,
    done: Vec<Done>,
    cur: Option<Current>,
}

struct Current {
    name: String,
    offset: u32,
    crc: crc32fast::Hasher,
    comp: Compress,
    size: u64,
    csize: u64,
}

fn dos_time() -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    let n = chrono::Utc::now();
    let t = (n.hour() << 11 | n.minute() << 5 | n.second() / 2) as u16;
    let d = (((n.year() - 1980).max(0) as u32) << 9 | n.month() << 5 | n.day()) as u16;
    (t, d)
}

impl ZipWriter {
    pub fn new() -> ZipWriter {
        ZipWriter { out_pos: 0, done: Vec::new(), cur: None }
    }

    fn emit(&mut self, buf: Vec<u8>) -> Bytes {
        self.out_pos += buf.len() as u64;
        Bytes::from(buf)
    }

    /// start_entry writes the local header of a new entry (the previous one must be finished).
    pub fn start_entry(&mut self, name: &str) -> Bytes {
        let (t, d) = dos_time();
        let mut h = Vec::with_capacity(30 + name.len());
        h.extend_from_slice(&0x04034b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&0x0808u16.to_le_bytes());
        h.extend_from_slice(&8u16.to_le_bytes());
        h.extend_from_slice(&t.to_le_bytes());
        h.extend_from_slice(&d.to_le_bytes());
        h.extend_from_slice(&[0u8; 12]);
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        let offset = self.out_pos as u32;
        self.cur = Some(Current {
            name: name.to_string(),
            offset,
            crc: crc32fast::Hasher::new(),
            comp: Compress::new(Compression::default(), false),
            size: 0,
            csize: 0,
        });
        self.emit(h)
    }

    fn deflate(cur: &mut Current, data: &[u8], flush: FlushCompress) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() / 2 + 64);
        let mut input = data;
        loop {
            let (before_in, before_out) = (cur.comp.total_in(), cur.comp.total_out());
            out.reserve(32 * 1024);
            let status = cur.comp.compress_vec(input, &mut out, flush);
            input = &input[(cur.comp.total_in() - before_in) as usize..];
            let produced = cur.comp.total_out() - before_out;
            let finished = matches!(status, Ok(flate2::Status::StreamEnd));
            if finished || (input.is_empty() && produced == 0) || status.is_err() {
                break;
            }
        }
        out
    }

    /// write appends data to the current entry.
    pub fn write(&mut self, data: &[u8]) -> Bytes {
        let Some(mut cur) = self.cur.take() else { return Bytes::new() };
        cur.crc.update(data);
        cur.size += data.len() as u64;
        let out = ZipWriter::deflate(&mut cur, data, FlushCompress::None);
        cur.csize += out.len() as u64;
        self.cur = Some(cur);
        self.emit(out)
    }

    /// finish_entry flushes the compressor and writes the data descriptor.
    pub fn finish_entry(&mut self) -> Bytes {
        let Some(mut cur) = self.cur.take() else { return Bytes::new() };
        let mut out = ZipWriter::deflate(&mut cur, &[], FlushCompress::Finish);
        cur.csize += out.len() as u64;
        let crc = cur.crc.finalize();
        out.extend_from_slice(&0x08074b50u32.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(cur.csize as u32).to_le_bytes());
        out.extend_from_slice(&(cur.size as u32).to_le_bytes());
        self.done.push(Done { name: cur.name, crc, csize: cur.csize as u32, size: cur.size as u32, offset: cur.offset });
        self.emit(out)
    }

    /// finish writes the central directory and the end record.
    pub fn finish(&mut self) -> Bytes {
        let start = self.out_pos as u32;
        let mut out = Vec::new();
        for e in &self.done {
            out.extend_from_slice(&0x02014b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0808u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes());
            let (t, d) = dos_time();
            out.extend_from_slice(&t.to_le_bytes());
            out.extend_from_slice(&d.to_le_bytes());
            out.extend_from_slice(&e.crc.to_le_bytes());
            out.extend_from_slice(&e.csize.to_le_bytes());
            out.extend_from_slice(&e.size.to_le_bytes());
            out.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0u8; 12]);
            out.extend_from_slice(&e.offset.to_le_bytes());
            out.extend_from_slice(e.name.as_bytes());
        }
        let size = out.len() as u32;
        out.extend_from_slice(&0x06054b50u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&(self.done.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.done.len() as u16).to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        self.emit(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn writes_a_zip_that_inflates_back() {
        let mut z = ZipWriter::new();
        let mut buf = Vec::new();
        let payload: Vec<u8> = (0..100_000u32).flat_map(|i| i.to_le_bytes()).collect();
        buf.extend_from_slice(&z.start_entry("a/b.bin"));
        for chunk in payload.chunks(7777) {
            buf.extend_from_slice(&z.write(chunk));
        }
        buf.extend_from_slice(&z.finish_entry());
        buf.extend_from_slice(&z.start_entry("empty"));
        buf.extend_from_slice(&z.finish_entry());
        buf.extend_from_slice(&z.finish());
        // end of central directory: 2 entries
        let eocd = &buf[buf.len() - 22..];
        assert_eq!(&eocd[..4], &0x06054b50u32.to_le_bytes());
        assert_eq!(u16::from_le_bytes([eocd[10], eocd[11]]), 2);
        // first entry: header(30)+name(7), then deflate stream ending before the descriptor
        let data = &buf[37..];
        let mut dec = flate2::read::DeflateDecoder::new(data);
        let mut got = Vec::new();
        dec.read_to_end(&mut got).unwrap();
        assert_eq!(got, payload);
    }
}
