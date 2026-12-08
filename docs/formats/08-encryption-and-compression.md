# Encryption and compression

Order on write: compress, then encrypt, then erasure-code. `PartSizes` and `Size` are the sizes after both; `PartASizes` and
`X-{V}-Internal-actual-size` are original sizes.

## Data stream cipher (DARE 2.0)

Status: verified (single-part objects).

The ciphertext is a sequence of packages: a 16-byte header, the encrypted payload, a 16-byte tag.

| Header bytes | Content |
|---|---|
| 0 | version `20` |
| 1 | cipher: `00` AES-256-GCM, `01` ChaCha20-Poly1305 |
| 2..3 | u16 little-endian: payload length minus 1 |
| 4..15 | 12-byte random value, the same in all packages of a stream; the top bit of byte 4 is set in the last package and clear in all others |

* Payload is 65536 bytes in every package except the last (1..65536).
* Nonce of package i (from 0): header bytes 4..15, with the last four bytes XORed with i as little-endian u32.
* Additional data: header bytes 0..3.
* All packages use the same cipher. An empty plaintext produces no packages.
* `encrypted = (n div 65536) * 65568 + (r + 32 if r > 0)` where `r = n mod 65536`.

An older version 1.0 stream (header byte 0 = `10`, then cipher, length minus 1, a u32 little-endian sequence number, 8 random
bytes; nonce = bytes 4..15, additional data = bytes 0..3) occurs only inside sealed keys of the oldest seal algorithm (read only).

## Object keys

Status: sealing verified; key generation read only.

Each encrypted object has a random 32-byte object key. A new one is
`HMAC-SHA-256(external key, "object-encryption-key generation" || 32 random bytes)`.

The **external key** is the customer's key (SSE-C) or a data key obtained from the KMS (SSE-S3, SSE-KMS). Sealing:

```
iv        = 32 random bytes
sealing   = HMAC-SHA-256(external key, iv || domain || "DAREv2-HMAC-SHA256" || "bucket/object")
sealed    = DARE 2.0 encryption of the object key under "sealing"   (64 bytes)
```

`domain` is `SSE-C`, `SSE-S3` or `SSE-KMS`. The path is the bucket and object name joined by one `/` and normalised (no empty
or `.` segments).

Oldest form, read only: seal algorithm `DARE-SHA256`, sealing key = `SHA-256(external key || iv)`, version 1.0 stream.

## Metadata keys

Status: verified except where noted. All are in `MetaSys`; values shown as base64 are stored as base64 text.

All names start with `X-{V}-Internal-Server-Side-Encryption-`.

| Suffix | Value | SSE-C | SSE-S3 | SSE-KMS |
|---|---|---|---|---|
| `Iv` | base64 of `iv` | x | x | x |
| `Seal-Algorithm` | `DAREv2-HMAC-SHA256` (plain text) | x | x | x |
| `Sealed-Key` | base64 of the sealed key | x | | |
| `S3-Sealed-Key` | base64 of the sealed key | | x | |
| `Kms-Sealed-Key` | base64 of the sealed key | | | x |
| `S3-Kms-Key-Id` | KMS key name (plain text) | | x | x |
| `S3-Kms-Sealed-Key` | base64 of the wrapped data key | | x | x |
| `Context` | base64 of the client's encryption context JSON; only when one was given (read only) | | | x |

The kind of encryption is recognised by which sealed-key name exists. A multipart upload also has
`X-{V}-Internal-Encrypted-Multipart` (empty value). A replicated SSE-C object may have `X-{V}-Replication-Ssec-Crc`.

Unrelated trap: `S3-Kms-Sealed-Key` is the wrapped **data key** of both SSE-S3 and SSE-KMS, while `Kms-Sealed-Key` is the sealed
**object key** of SSE-KMS.

## KMS context and built-in key

Status: verified for the built-in key; external KMS servers read only.

* SSE-S3 context: `{"<bucket>":"<bucket>/<object>"}`.
* SSE-KMS context: the client's context, with `"<bucket>":"<bucket>/<object>"` added when it has no entry named after the
  bucket. The stored `Context` is the client's context only.
* Serialisation: a JSON object with keys sorted by bytes, no spaces; `{}` when empty. Strings use JSON escaping that also
  escapes `<`, `>`, `&` (read only).

A built-in key is configured as `<name>:<base64 of 32 bytes>`. A wrapped data key is:

```
ciphertext+tag (48 bytes) || iv (16 bytes) || nonce (12 bytes)
sealing key = HMAC-SHA-256(master key, iv)
AES-256-GCM(sealing key, nonce, data key, additional data = serialised context)
```

An older wrapped form is JSON `{"aead":"AES-256-GCM-HMAC-SHA-256"|"ChaCha20Poly1305","id":..,"iv":<b64>,"nonce":<b64>,"bytes":<b64>}`
(verified for the AES variant). The ChaCha variant derives its sealing key with HChaCha20(master key, iv) (read only).

With an external KMS the wrapped key is an opaque value produced by that server; store and return it unchanged.

## Encrypting data

Status: single part verified; multipart read only.

* Simple upload: one DARE stream under the object key.
* Multipart: each part is its own DARE stream under `HMAC-SHA-256(object key, part number as u32 little-endian)`. Sizes in
  `PartSizes` are of the encrypted parts. The object is multipart-encrypted when the multipart key exists; the original size is
  then the sum over parts of the decrypted sizes.

## ETags of encrypted objects

Status: partly verified. The SSE-S3 and SSE-C rules were checked on fixtures; the SSE-KMS client ETag rule and the
multipart notes are read only.

* The stored `etag` is the hex of a DARE stream (48 bytes, 96 hex digits) containing 16 bytes, under
  `HMAC-SHA-256(object key, "SSE-etag")`.
* SSE-S3: unsealing yields the MD5 of the plaintext, which is what clients are shown.
* SSE-C and SSE-KMS: clients are shown the **last 32 hex digits of the stored value**, without unsealing.
* Multipart: the stored ETag has the `<hex>-N` form and is not sealed (read only).
* Sealed part ETags appear in `part.N.meta` (read only).

## Encrypted metadata values

Status: read only.

Some values stored beside an encrypted object are themselves encrypted: a DARE 2.0 stream under
`HMAC-SHA-256(object key, label)`. Labels: `object-checksum` (checksum blob), `compression-index` (seek index). An empty value
stays empty.

## Compression

Status: read only (no fixture object is compressed; `reference_s2/` holds sample streams of the codec).

* Marker: `X-{V}-Internal-compression` = `klauspost/compress/s2`. Older value `golang/snappy/LZ77` means a Snappy framed
  stream.
* `X-{V}-Internal-actual-size` holds the original size; `PartASizes` the original size of each part. Each part is compressed on
  its own.
* The stream is the public S2 framed format: chunks of a 1-byte type and a 3-byte little-endian length. It starts with
  `ff 06 00 00 "S2sTwO"`. Types: `00` compressed block, `01` uncompressed block (both start with a masked CRC-32C of the
  uncompressed data, `rotate_right(crc, 15) + 0xa282ead8`, little-endian), `fe` padding, `99` index.
* When the object is also encrypted, the stream is padded with skippable padding chunks to a multiple of 256 bytes.

### Seek index

Written only for parts whose original size exceeds 8 MiB; stored in `PartIdx` (and `i` of the part record), encrypted for
encrypted objects. The stored bytes are the body of an S2 index chunk with its fixed parts removed:

```
varint  total uncompressed size
varint  total compressed size (-1 if unknown)
varint  estimated uncompressed block size
varint  number of entries (at most 65536)
byte    1 if uncompressed offsets are stored, else 0
        [varint per entry: first = offset; later = offset - (previous + block size)]
varint per entry (compressed offsets):
        predicted = block size / 2
        first = offset; later d = offset - (previous + predicted), then predicted = predicted + d / 2
```

Varints are zigzag-encoded LEB128. Without stored uncompressed offsets entry i is at `i * block size`. Division truncates
toward zero. The full chunk, if needed by a library, is `99`, 3-byte length, `"s2idx\0"`, the stored bytes, u32 little-endian
total chunk size, `"\0xdi2s"`.
