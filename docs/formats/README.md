# On-disk format of compatibility mode

These documents describe what a server in compatibility mode finds on its drives and what it must write there, so that a
reader and writer can be built from them alone. Compatibility mode must both read and write this format exactly. Data that
belongs to a feature the implementation does not offer must survive untouched.

## Documents

| File | Contents |
|---|---|
| [01-drive-layout-and-format-record.md](01-drive-layout-and-format-record.md) | drive tree, the system volume, `format.json`, pool and set selection |
| [02-object-metadata.md](02-object-metadata.md) | `xl.meta` and its versions, inline data, metadata keys, delete markers, `xl.json` |
| [03-erasure-and-bitrot.md](03-erasure-and-bitrot.md) | shard distribution, Reed-Solomon, shard files, checksums, ETags |
| [04-multipart.md](04-multipart.md) | pending uploads, part records, completion, the object checksum blob |
| [05-writer-rules.md](05-writer-rules.md) | atomicity, ordering, quorum, reading across drives, cleanup |
| [06-bucket-settings.md](06-bucket-settings.md) | per-bucket settings record and the older per-file settings |
| [07-iam-and-config.md](07-iam-and-config.md) | server configuration, identities, policies, encryption of these records |
| [08-encryption-and-compression.md](08-encryption-and-compression.md) | server-side encryption, key sealing, stream ciphers, compression |
| [09-background-state.md](09-background-state.md) | healing, scanner, usage, pools, rebalance, tiers, replication, batch jobs |

## Name placeholders

The repository does not allow certain vendor words in text files. Several stored names contain them. Wherever one of the
placeholders below appears, write the listed bytes; the braces are not part of the stored name.

| Placeholder | Bytes (hex) | Note |
|---|---|---|
| `{v}` | `6D 69 6E 69 6F` | five lower-case ASCII letters; line 1 of `tests/fixtures/vendor_compat.txt` |
| `{V}` | `4D 69 6E 69 6F` | the same with a capital first letter |
| `{Vx}` | `4D 69 6E 49 4F` | capitals at positions 1, 4 and 5 |
| `{fork}` | `73 69 6C 6F` | four lower-case ASCII letters, the name of the continuation product |
| `{FORK}` | `53 49 4C 4F` | the same, all capitals |

The system volume is the directory `.{v}.sys` (also line 2 of `tests/fixtures/vendor_compat.txt`). It is written `SYS/`
in paths in these documents. Internal metadata keys start with `x-{v}-internal-` or `X-{V}-Internal-`. Both spellings
occur in stored data; each document gives the spelling that is written, and a reader compares the prefix without regard to
case.

## Encoding conventions

Status: verified on fixture bytes.

* **MessagePack** is used for binary records. When writing:
  * a field of a signed integer type uses a fixint for -32..127, otherwise the smallest of `d0 d1 d2 d3`;
  * a field of an unsigned integer type uses a positive fixint up to 127, otherwise the smallest of `cc cd ce cf`;
  * strings use fixstr, `d9`, `da`, `db`; byte strings `c4`, `c5`, `c6`; maps fixmap, `de`, `df`; arrays fixarray, `dc`,
    `dd`; null is `c0`; booleans `c2`/`c3`.

  Which integer fields are signed is stated per record where it matters ("int" or "uint"). A reader accepts any width.
* **MessagePack time** is an extension of type 5 and length 12: `c7 0c 05`, then a big-endian signed 64-bit count of Unix
  seconds, then a big-endian unsigned 32-bit nanosecond part. The "zero time" is seconds = -62135596800 (year 1), bytes
  `ff ff ff f1 88 6e 09 00 00 00 00 00`. It means "never set".
* **Maps.** Records with named fields are maps with the field names as string keys, written in the order given here.
  Free-form string maps (metadata) have no defined order; a reader must not depend on it. Metadata values may contain bytes
  that are not valid UTF-8 and must be preserved.
* **Versioned binary header.** Several records start with four bytes: a little-endian u16 format number and a
  little-endian u16 version number, followed by MessagePack. This is written "header (F, V)".
* **JSON** records are written compactly (no white space) with keys in the order given. JSON times are RFC 3339 with up to
  nanosecond precision and trailing zeros removed; the zero time is `0001-01-01T00:00:00Z`.
* **UUIDs** are stored as 16 raw bytes in binary records and in the canonical lower-case 36-character form in paths and
  JSON.

## Verification status

Each section carries one of: **verified** (checked against bytes in `tests/fixtures`), **partly verified** (the text says
which part), **read only** (taken from the original's source; no fixture exercises it).

What was checked, with independent decoders written for the purpose:

* `reference_oracle/single.tar.gz` (one drive): 77 `xl.meta` files, 87 versions: container layout, metadata checksum,
  version signatures, byte-exact re-encoding of the object records, bitrot checksums of part files and inline shards,
  distribution of non-system objects, single-part ETags.
* `reference_oracle/four.tar.gz` (four drives, 2+2): 312 `xl.meta` files, 352 versions: the same, plus Reed-Solomon parity
  of 85 shard groups.
* Both archives: `format.json` version 3, the bucket settings record (`.metadata.bin` container, keys, order),
  system-object distribution, upload directory naming, upload distribution, part records, a CRC64NVME checksum blob,
  usage cache, scanner cycle record, usage summary, background healing state.
* `reference_iam/` volumes and vectors: IAM and configuration records in plain, password-encrypted and KMS-encrypted form,
  token signatures, tier configuration plain and encrypted, site replication state, the stream cipher used for records.
* Object encryption: SSE-S3 (decrypted, ETag recovered), SSE-C and SSE-KMS (decrypted).
* `reference_pools/`: heal retry list, pool decommission state, rebalance state.
* `vendor_compat_bytes/`: the embedded legacy object record and its signature.

## What could not be determined or verified

Not exercised by any fixture (described from source only):

1. Selection of an erasure set among several sets (all fixtures have one set), and the older `format.json` versions.
2. `xl.meta` minor versions 0 to 2, header versions 1 and 2, the `xl.json` object layout on disk (only the embedded record
   and its signature were checked).
3. Compressed objects, their seek index, and encrypted multipart objects.
4. Free versions, transitioned (tiered) objects, restored copies, replication keys, purge status.
5. Healing tracker, replication resync and retry files, batch job definitions and reports.
6. Older usage-cache versions (1 to 7).

Not described in full, and why:

7. The S2 block encoding itself: it is the public S2 format; only the framing and index used here are given.
8. The listing cache under `.metacache/`: rebuildable; its block layout was not analysed.
9. The contents of the individual server configuration subsystems (which keys each has and their defaults).
10. The stored etcd form of IAM records, used only when an external etcd is configured.
11. Which Content-MD5 or random value is sealed as the ETag of SSE-C and SSE-KMS objects. Clients never see the unsealed
    value (see document 08). In the fixtures it is not the MD5 of the plaintext; for SSE-C it is not the MD5 of the
    ciphertext either (that comparison was not made for SSE-KMS).
12. The byte-level behaviour of readers on damaged input, beyond what is stated.

The source read is the continuation of the original product that the repository's compatibility work refers to. Some
records (deletion tombstones, revocation boundaries, batch job submitter envelope) exist there and may be absent from data
written by older releases; the documents mark them where known, but which release introduced which field was not
determined.
