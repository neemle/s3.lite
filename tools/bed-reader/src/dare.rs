//! Opening a server-side encrypted (SSE-S3) system record under the built-in KMS key `name:base64` (storage
//! specification, part 3 nodes A and B, and section 3 for the DARE 2.0 stream).

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::ChaCha20Poly1305;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::SYSTEM_BUCKET;
use crate::record::Record;

const HEADER: usize = 16;
const TAG: usize = 16;

fn nonce_bytes(bytes: &[u8]) -> Result<[u8; 12], String> {
    bytes.try_into().map_err(|_| "a nonce is not 12 bytes".to_string())
}

fn open_aes(key: &[u8], nonce: [u8; 12], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "a key is not 32 bytes")?;
    let opened = cipher.decrypt(&aes_gcm::Nonce::from(nonce), Payload { msg, aad });
    opened.map_err(|_| "the authentication of an AES-GCM package fails".to_string())
}

fn open_chacha(key: &[u8], nonce: [u8; 12], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new_from_slice(key).map_err(|_| "a key is not 32 bytes")?;
    let opened = cipher.decrypt(&chacha20poly1305::Nonce::from(nonce), Payload { msg, aad });
    opened.map_err(|_| "the authentication of a ChaCha20-Poly1305 package fails".to_string())
}

/// the plaintext of a DARE 2.0 stream
pub fn stream(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let (mut out, mut at, mut number) = (Vec::new(), 0usize, 0u32);
    while at < data.len() {
        let broken = || format!("not a DARE 2.0 stream at byte {at}");
        let header = data.get(at..at + HEADER).ok_or_else(broken)?;
        let end = at + HEADER + usize::from(u16::from_le_bytes([header[2], header[3]])) + 1 + TAG;
        let last = header[4] & 0x80 != 0;
        if header[0] != 0x20 || end > data.len() || last != (end == data.len()) {
            return Err(broken());
        }
        let mut nonce = nonce_bytes(&header[4..16])?;
        for (byte, counter) in nonce[8..].iter_mut().zip(number.to_le_bytes()) {
            *byte ^= counter;
        }
        let open = match header[1] {
            0 => open_aes,
            1 => open_chacha,
            id => return Err(format!("unknown DARE cipher {id} at byte {at}")),
        };
        out.extend(open(key, nonce, &data[at + HEADER..end], &header[..4])?);
        (at, number) = (end, number + 1);
    }
    Ok(out)
}

fn mac(key: &[u8], message: &[u8]) -> Result<Vec<u8>, String> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).map_err(|_| "an HMAC key is refused")?;
    mac.update(message);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn entry<'a>(record: &'a Record, name: &str) -> Result<&'a [u8], String> {
    let mark = "server-side-encryption-";
    let mut all = record.meta.iter().filter(|(key, _)| key.to_lowercase().split(mark).nth(1) == Some(name));
    let found = all.next();
    if all.next().is_some() {
        return Err(format!("two sealing entries {name}"));
    }
    found.map(|(_, value)| value.as_slice()).ok_or_else(|| format!("no sealing entry {name}"))
}

fn decoded(record: &Record, name: &str) -> Result<Vec<u8>, String> {
    STANDARD.decode(entry(record, name)?).map_err(|e| format!("{name}: {e}"))
}

pub fn unseal(record: &Record, relative: &str, kms_key: &str) -> Result<Vec<u8>, String> {
    let path = format!("{SYSTEM_BUCKET}/{relative}");
    let master = kms_key.split_once(':').ok_or("the KMS key is not name:base64")?.1;
    let master = STANDARD.decode(master).map_err(|e| format!("KMS key: {e}"))?;
    // ciphertext with its tag, IV (16), nonce (12)
    let data_key = decoded(record, "s3-kms-sealed-key")?;
    let cut = data_key.len().checked_sub(28).ok_or("the sealed data key is too short")?;
    let (sealed, rest) = data_key.split_at(cut);
    let (iv, nonce) = rest.split_at(16);
    let context = serde_json::json!({ SYSTEM_BUCKET: path }).to_string();
    let external = open_aes(&mac(&master, iv)?, nonce_bytes(nonce)?, sealed, context.as_bytes())?;
    let mut bound = decoded(record, "iv")?;
    bound.extend_from_slice(b"SSE-S3");
    bound.extend_from_slice(entry(record, "seal-algorithm")?);
    bound.extend_from_slice(path.as_bytes());
    let object_key = stream(&mac(&external, &bound)?, &decoded(record, "s3-sealed-key")?)?;
    stream(&object_key, &record.data)
}
