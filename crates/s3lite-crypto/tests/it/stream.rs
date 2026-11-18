//! DARE object streams: encrypt, decrypt with a range, tamper detection.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
use std::io::Cursor;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// An AsyncWrite whose bytes stay readable after the writer was boxed away.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl AsyncWrite for Sink {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Poll::Ready(Ok(buffer.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn key() -> ObjectKey {
    generate_key(&EXT_KEY, None)
}

fn plaintext(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

async fn encrypt(data: &[u8], key: ObjectKey) -> Vec<u8> {
    let r: Box<dyn AsyncRead + Send + Unpin> = Box::new(Cursor::new(data.to_vec()));
    let mut out = Vec::new();
    encrypt_single_part(r, key).read_to_end(&mut out).await.unwrap();
    out
}

async fn decrypt(ct: &[u8], key: ObjectKey, offset: i64, length: i64) -> std::io::Result<Vec<u8>> {
    let sink = Sink::default();
    let mut w = decrypt_single_part(Box::new(sink.clone()), offset, length, key);
    w.write_all(ct).await?;
    w.shutdown().await?;
    let out = sink.0.lock().unwrap().clone();
    Ok(out)
}

#[tokio::test]
async fn ciphertext_adds_a_header_and_a_tag_per_64k_package() {
    for (plain, packages) in [(1usize, 1usize), (100, 1), (65536, 1), (65537, 2), (200_000, 4)] {
        let ct = encrypt(&plaintext(plain), key()).await;
        assert_eq!(ct.len(), plain + 32 * packages, "plain size {plain}");
    }
    assert!(encrypt(&[], key()).await.is_empty(), "an empty object has an empty ciphertext");
}

#[tokio::test]
async fn single_part_round_trip_over_several_packages() {
    let (k, data) = (key(), plaintext(150_000));
    let ct = encrypt(&data, k).await;
    assert_ne!(&ct[16..116], &data[..100], "the payload is not stored in the clear");
    assert_eq!(decrypt(&ct, k, 0, data.len() as i64).await.unwrap(), data);
}

#[tokio::test]
async fn range_decrypt_skips_to_the_offset_and_stops_at_the_length() {
    let (k, data) = (key(), plaintext(5000));
    let ct = encrypt(&data, k).await;
    assert_eq!(decrypt(&ct, k, 10, 100).await.unwrap(), data[10..110].to_vec());
    assert_eq!(decrypt(&ct, k, 4990, 1_000_000).await.unwrap(), data[4990..].to_vec());
}

#[tokio::test]
async fn a_flipped_ciphertext_byte_is_detected() {
    let (k, data) = (key(), plaintext(3000));
    let mut ct = encrypt(&data, k).await;
    ct[100] ^= 0x01;
    assert!(decrypt(&ct, k, 0, 3000).await.is_err());
    let ct = encrypt(&data, k).await;
    assert!(decrypt(&ct, key(), 0, 3000).await.is_err(), "another object key");
    assert!(decrypt(&ct[..ct.len() - 1], k, 0, 3000).await.is_err(), "truncated package");
}

#[tokio::test]
async fn multipart_parts_use_independent_keys() {
    let (k, data) = (key(), plaintext(777));
    let r: Box<dyn AsyncRead + Send + Unpin> = Box::new(Cursor::new(data.clone()));
    let mut ct = Vec::new();
    encrypt_multi_part(r, 3, k).read_to_end(&mut ct).await.unwrap();
    let part_key = |id: u32| ObjectKey(k.derive_part_key(id));
    assert_eq!(decrypt(&ct, part_key(3), 0, 777).await.unwrap(), data);
    assert!(decrypt(&ct, part_key(4), 0, 777).await.is_err());
    assert!(decrypt(&ct, k, 0, 777).await.is_err(), "the object key itself does not open a part");
}
