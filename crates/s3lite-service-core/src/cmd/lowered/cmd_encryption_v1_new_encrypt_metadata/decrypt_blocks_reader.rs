use s3lite_sio as sio;
use crate::cmd::{
    SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE,
    hmac_sha256,
};
use std::sync::Arc;
use s3lite_types::cmd::ObjectPartInfo;
use anyhow::Result;
use std::io::Read;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::reader_decrypt::new_decrypt_reader_with_object_key;
use crate::cmd::lowered::cmd_encryption_v1_new_encrypt_metadata::shared_reader::SharedReader;

// DecryptBlocksReader - decrypts multipart parts, while implementing
// a io.Reader compatible interface.
pub struct DecryptBlocksReader {
    // Source of the encrypted content that will be decrypted
    pub reader: Arc<parking_lot::Mutex<Box<dyn Read + Send>>>,
    // Current decrypter for the current encrypted data block
    pub decrypter: Option<Box<dyn Read + Send>>,
    // Start sequence number
    pub start_seq_num: u32,
    // Current part index
    pub part_index: usize,
    // Parts information
    pub parts: Vec<ObjectPartInfo>,

    pub object_encryption_key: Vec<u8>,
    pub part_dec_rel_offset: i64,
    pub part_enc_rel_offset: i64,
}

impl DecryptBlocksReader {
    /// A reader that starts at the DARE package `seq_number` of the part `part_index` of the encrypted stream.
    pub fn new(reader: Box<dyn Read + Send>, seq_number: u32, part_index: usize, parts: Vec<ObjectPartInfo>, object_encryption_key: Vec<u8>) -> Self {
        Self {
            reader: Arc::new(parking_lot::Mutex::new(reader)),
            decrypter: None,
            start_seq_num: seq_number,
            part_index,
            parts,
            object_encryption_key,
            part_dec_rel_offset: seq_number as i64 * SSEDARE_PACKAGE_BLOCK_SIZE,
            part_enc_rel_offset: seq_number as i64 * (SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE),
        }
    }

    pub fn build_decrypter(&mut self, part_id: i32) -> Result<()> {
        let part_i_dbin: [u8; 4] = (part_id as u32).to_le_bytes(); // marshal part ID

        // derive part encryption key from part ID and object key
        let part_encryption_key = hmac_sha256(&self.object_encryption_key, &part_i_dbin[..]);

        // Limit the reader, so the decryptor doesn't receive bytes
        // from the next part (different DARE stream)
        let enc_len_to_read = self.parts[self.part_index].size - self.part_enc_rel_offset;
        let limited: Box<dyn Read + Send> = Box::new(SharedReader(self.reader.clone()).take(enc_len_to_read as u64));
        let decrypter = new_decrypt_reader_with_object_key(limited, &part_encryption_key, self.start_seq_num)?;

        self.decrypter = Some(decrypter);
        Ok(())
    }

    /// Reads from the current part, which holds more than the buffer.
    pub fn read_in_part(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.decrypter.as_mut().unwrap().read(buffer)?;
        if count == 0 && !buffer.is_empty() {
            return Ok(0); // io.EOF
        }
        self.part_dec_rel_offset += count as i64;
        Ok(count)
    }

    /// Reads the rest of the current part and goes on in the next one.
    pub fn read_to_part_end(&mut self, buffer: &mut [u8], unread_len: usize) -> std::io::Result<usize> {
        self.decrypter.as_mut().unwrap().read_exact(&mut buffer[..unread_len])?;

        // We should now proceed to next part, reset all
        // values appropriately.
        self.part_enc_rel_offset = 0;
        self.part_dec_rel_offset = 0;
        self.start_seq_num = 0;

        self.part_index += 1;
        if self.part_index == self.parts.len() {
            return Ok(unread_len); // Go: return n1, io.EOF
        }

        let count = self.parts[self.part_index].number;
        self.build_decrypter(count as i32).map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err.to_string()))?;

        let next_len = self.decrypter.as_mut().unwrap().read(&mut buffer[unread_len..])?;
        if next_len == 0 && !buffer[unread_len..].is_empty() {
            return Ok(unread_len); // io.EOF of the next part right away: hand out what we have
        }

        self.part_dec_rel_offset += next_len as i64;
        Ok(unread_len + next_len)
    }
}

impl Read for DecryptBlocksReader {
    // Go returns len(p) because sio's DecryptReader always fills p; the Rust sio reader may return short reads
    // (e.g. at a DARE package boundary), so report the number of bytes actually produced.
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.part_index >= self.parts.len() {
            // (Go would index out of range; after EOF has been returned we keep returning EOF)
            return Ok(0);
        }
        let dec_part_size = sio::decrypted_size(self.parts[self.part_index].size as u64).unwrap_or_default();
        let unread_part_len = dec_part_size as i64 - self.part_dec_rel_offset;
        if (buffer.len() as i64) < unread_part_len {
            return self.read_in_part(buffer);
        }
        self.read_to_part_end(buffer, unread_part_len as usize)
    }
}
