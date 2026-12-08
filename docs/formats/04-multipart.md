# Multipart uploads

## Location and identifier

Status: directory shape and hash verified; the client identifier read only.

```
SYS/multipart/<hex SHA-256 of "bucket/object">/<uuid>x<unix nanoseconds>/
    xl.meta                      upload record
    <data dir>/part.N            shard files
    <data dir>/part.N.meta       one record per uploaded part
```

The upload id given to the client is base64url without padding of `<deployment id>.<uuid>x<nanoseconds>`. The directory name
is the text after the first `.` of the decoded value. An identifier that does not decode is used as it is.

## Upload record

Status: verified.

An `xl.meta` with one object version, written to every drive when the upload starts:

* `Size` 0 and empty part arrays;
* erasure parameters, distribution (from the target name) and the data directory UUID are fixed now and used for the final
  object;
* version id is zero, or in a versioned bucket the id the final object will get;
* inline entry present and empty;
* `MetaSys`: `x-{v}-internal-multipart-v1-bucket` and `-object` name the target (plus encryption and compression keys when
  they apply);
* `MetaUsr`: the headers of the initiating request.

## Part upload

Status: record verified; procedure read only.

The shards are first written to `SYS/tmp/<uuid>x<nanoseconds>/part.N`, renamed into the upload's data directory, and then
`part.N.meta` is written. Uploading the same number again replaces both.

`part.N.meta` is a MessagePack map:

| Key | Type | Meaning | Omitted when empty |
|---|---|---|---|
| `e` | str | part ETag (for encrypted uploads the sealed form) | no |
| `n` | int | part number | no |
| `s` | int | stored size of the part | no |
| `as` | int | original size | no |
| `mt` | time | modification time | no |
| `i` | bin | compression seek index | yes |
| `crc` | map str to str | checksums; keys `CRC32`, `CRC32C`, `SHA1`, `SHA256`, `CRC64NVME`; values base64 | yes |
| `err` | str | error text | yes |

## Completion

Status: read only.

1. Read `part.N.meta` of every listed part with read quorum; the client's ETags and checksums must match.
2. Every part except the last must have an original size of at least 5 MiB. At most 10000 parts; object at most 5 TiB.
3. Build the final version: `PartNums`, `PartSizes`, `PartASizes` (and `PartIdx`) from the records, `Size` = sum of stored
   sizes. Remove the two upload-target keys and the upload checksum keys. Set `etag` (document 03),
   `X-{V}-Internal-actual-size` and, if checksums exist, `x-{v}-internal-crc`.
4. Delete all `part.N.meta` files and the `part.N` files that are not listed.
5. Commit from the upload directory to the object exactly as in document 05 (data directory, then `xl.meta`).
6. Remove the upload directory.

Aborting removes the upload directory. Stale uploads are removed periodically (configurable expiry, default 24 h).

## Checksum blob (`x-{v}-internal-crc`)

Status: single CRC64NVME form verified; the rest read only.

One or more records back to back:

```
uvarint  type bit mask
bytes    digest (length by algorithm)
if mask has MULTIPART:
    uvarint  number of parts
    if mask has INCLUDES_MULTIPART:
        digest of each part, concatenated
```

| Bit value | Meaning | Digest bytes |
|---|---|---|
| 1 | trailing (arrived as a trailer) | |
| 2 | SHA-256 | 32 |
| 4 | SHA-1 | 20 |
| 8 | CRC-32 (IEEE) | 4 |
| 16 | CRC-32C | 4 |
| 32 | invalid | |
| 64 | MULTIPART | |
| 128 | INCLUDES_MULTIPART | |
| 256 | CRC-64/NVME | 8 |
| 512 | full-object checksum | |

CRC digests are big-endian. The uvarint is the unsigned LEB128 form. A multipart value without the full-object bit is
presented as `<base64>-<parts>`; CRC-64/NVME is always treated as full-object. For encrypted objects the whole blob is
encrypted as a metadata value with the label `object-checksum` (document 08).
