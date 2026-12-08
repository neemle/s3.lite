# Object metadata: `xl.meta`

Placeholders and encodings: [README.md](README.md). One `xl.meta` per object per drive holds every version of that object.
The copies on different drives differ only in the drive's shard number and in the inline shard bytes.

## Container, version 1.3

Status: verified. This is the version a writer produces.

| Part | Bytes |
|---|---|
| magic | `58 4C 32 20` (`"XL2 "`) |
| major | u16 little-endian, `1` |
| minor | u16 little-endian, `3` |
| metadata block | MessagePack bin32: `c6`, u32 big-endian length, the block. The writer always uses bin32 |
| block checksum | `ce`, u32 big-endian: the low 32 bits of XXH64 (seed 0) of the block. Always these 5 bytes |
| inline data | everything after the checksum, up to end of file; may be empty |

A higher major number must be rejected.

### Metadata block

A sequence of MessagePack values:

1. uint header version = `3`
2. uint metadata version = `3`
3. int number of versions
4. per version: bin (version header), then bin (version body)

Header or metadata versions above 3 are rejected.

### Version header

An array of 7:

| # | Type | Meaning |
|---|---|---|
| 0 | bin, 16 bytes | version id; all zero is the "null" version |
| 1 | int | modification time, Unix nanoseconds |
| 2 | bin, 4 bytes | signature (below) |
| 3 | uint | type: 1 object, 2 delete marker, 3 legacy object |
| 4 | uint | flags: 1 free version, 2 uses a data directory, 4 inline data |
| 5 | uint | parity shard count; 0 when not an object |
| 6 | uint | data shard count; 0 when not an object |

Note the order: parity comes before data. Observed (type, flags) pairs are (1,2), (1,6), (2,0). "Uses a data directory" is
cleared only for an object whose data was moved to a remote tier and is not restored locally.

### Version body

A map with these keys, in this order; the record matching the type is present:

| Key | Present | Value |
|---|---|---|
| `Type` | always | uint, same as in the header |
| `V1Obj` | type 3 | legacy object record |
| `V2Obj` | type 1 | object record |
| `DelObj` | type 2 | delete marker record |
| `v` | always | uint64: build time of the writing release as Unix seconds (0 in the fixtures) |

### Object record (`V2Obj`)

A map in this order (18 entries, or 17 when `PartIdx` is absent):

| Key | Type | Meaning |
|---|---|---|
| `ID` | bin 16 | version id |
| `DDir` | bin 16 | data directory UUID |
| `EcAlgo` | uint | 1 = Reed-Solomon |
| `EcM` | int | data shards |
| `EcN` | int | parity shards |
| `EcBSize` | int | erasure block size in bytes |
| `EcIndex` | int | the shard number held by **this** drive, 1-based |
| `EcDist` | array of uint | shard number per drive position (document 03) |
| `CSumAlgo` | uint | 1 = HighwayHash |
| `PartNums` | array of int | part numbers, ascending |
| `PartETags` | array of str, or null | null unless at least one part has a non-empty ETag here (multipart objects in the fixtures have null) |
| `PartSizes` | array of int | stored size of each part (after compression and encryption) |
| `PartASizes` | array of int, or null | original size of each part |
| `PartIdx` | array of bin | compression seek index per part; the key is omitted when no part has one |
| `Size` | int | total stored size |
| `MTime` | int | modification time, Unix nanoseconds |
| `MetaSys` | map str to bin, or null | internal metadata; an empty map is written as `80` |
| `MetaUsr` | map str to str, or null | user-visible metadata |

An object record is valid when the algorithm values are known, data > 0, data >= parity, parity >= 0 and the time is positive.

### Delete marker record (`DelObj`)

A map: `ID` (bin 16), `MTime` (int, nanoseconds), `MetaSys` (map str to bin; key omitted when there is none, an empty map is
also seen). Valid when the time is positive.

### Order of versions

Versions are stored newest first. Between two entries the one that sorts first has, in this order of comparison: the later
modification time; then the lower type number; then the larger signature; then the larger version id; then the larger flags.
A new version is inserted before the first existing entry whose time is not later than its own. Writing a version whose id
already exists (any type) replaces that entry, and the list is re-sorted.

The number of versions per object is limited by a configuration value (`api object_max_versions`); the default is the
largest signed 64-bit number.

## Signature

Status: verified (439 versions, and the legacy form against `vendor_compat_bytes`).

Four bytes that are equal on all drives for the same logical version.

`mapHash(map, seed)`: start with `seed`; for every entry XOR in
`((XXH3-64(key) ^ 0x4ee3bbaf7ab2506b) + (XXH3-64(value) ^ 0x8da4c8da66194257)) mod 2^64`.
The order of entries does not matter.

Final step for every type: from the 64-bit value `h`, take the low 32 bits of `h ^ (h >> 32)` and store them little-endian.

* **Object.** Take a copy of the record with `EcIndex` = 0, `PartETags` null if all are empty, `PartASizes` null if empty,
  `MetaSys` and `MetaUsr` null (`c0`). Encode it exactly as the object record map.
  `h = mapHash(MetaUsr, 0xc2b40bbac11a7295) ^ mapHash(MetaSys, 0x1bbc7e1dde654743) ^ XXH64(encoded copy)`.
* **Delete marker.** `h = mapHash(MetaSys, 0x1bbc7e1dde654743) ^ XXH64(map of two entries: ID, MTime)`.
* **Legacy object.** Take a copy with the erasure index 0 and the release string empty;
  `h = mapHash(metadata strings, 0xc2b40bbac11a7295)`; replace the metadata map by an empty map (`80`);
  `h ^= XXH64(MessagePack of the copy)`.

A version that cannot be signed gets the bytes `65 72 72 00`.

## Inline data

Status: verified; the size rule is read only.

The inline section is empty, or: one byte `01`, then a MessagePack map of str to bin. The key is the version id in canonical
UUID form, or `null` for the null version. The value is this drive's shard of that version **with bitrot framing**, exactly as
a part file would hold it (document 03). An empty object has an entry with an empty value.

An object version with inline data has the flag 4 in its header and the key `x-{v}-internal-inline-data` = `true` in
`MetaSys`; it still has a data directory UUID, but no directory. Entries that belong to no version, or a damaged tail, are
dropped while valid leading entries are kept. A writer replaces the entry of a version when it writes data for it (or its
size is 0).

When to inline (writer choice, kept for compatibility): the framed shard size of one drive for the original object size is at
most the inline limit (default 128 KiB, `storage_class inline_block`); in a versioned bucket, at most one eighth of that. The
healing path uses the full limit. Multipart objects are never inline.

## Internal metadata keys (`MetaSys`)

Any key beginning with the internal prefix (case-insensitive) belongs in `MetaSys`; all others in `MetaUsr`.

Status "verified" means the key occurs in a fixture.

| Key | Value | Status |
|---|---|---|
| `x-{v}-internal-inline-data` | `true` | verified |
| `X-{V}-Internal-actual-size` | decimal original size (multipart and compressed objects) | verified (multipart) |
| `x-{v}-internal-crc` | checksum blob (document 04) | verified |
| `X-{V}-Internal-compression` | compression scheme name (document 08) | read only |
| `X-{V}-Internal-Encrypted-Multipart` | empty | read only |
| `X-{V}-Internal-Server-Side-Encryption-*` | see document 08 | verified |
| `x-{v}-internal-multipart-v1-bucket`, `-object` | target of a pending upload | verified |
| `x-{v}-internal-erasure-upgraded` | `"<old parity>-><new parity>"` | read only |
| `x-{v}-internal-objectlock-retention-timestamp`, `-objectlock-legalhold-timestamp`, `x-{v}-internal-tagging-timestamp` | RFC 3339 nanosecond, UTC | verified (retention) |
| `x-{v}-internal--metacache-part-0` (two hyphens) | JSON `{"f":..,"l":..,"eos":..}` on listing cache objects | verified |
| `x-{v}-internal-replication-status` | `<target ARN>=<STATUS>;` repeated; STATUS `PENDING`, `COMPLETED`, `FAILED` (older: `COMPLETE`) | read only |
| `x-{v}-internal-replication-timestamp` | RFC 3339 nanosecond, UTC | read only |
| `x-{v}-internal-replica-status`, `x-{v}-internal-replica-timestamp` | `REPLICA`; time | read only |
| `x-{v}-internal-purgestatus` | `<target ARN>=<STATUS>;` with `PENDING`, `COMPLETE`, `FAILED` | read only |
| `x-{v}-internal-replication-reset-<target ARN>` | `<HTTP date>;<reset id>` | read only |
| `x-{v}-internal-transition-status` | `complete` when the data is on a tier | read only |
| `x-{v}-internal-transition-tier` | tier name | read only |
| `x-{v}-internal-transitioned-object` | object name on the tier | read only |
| `x-{v}-internal-transitioned-versionID` | version id on the tier | read only |
| `x-{v}-internal-free-version` | empty; marks a free version | read only |
| `x-{v}-internal-restore-attempt` | id of a running restore | read only |
| `x-{v}-internal-archive-type`, `x-{v}-internal-archive-info` | index of a zip object's members | read only, content not analysed |

Never persisted, although they appear in requests: `X-{V}-Internal-healing`, `X-{V}-Internal-data-mov`, and the keys ending in
`tier-free-versionID`, `tier-free-marker`, `tier-skip-fvid`.

Keys that are not listed must be preserved when a version is rewritten.

## User metadata (`MetaUsr`)

Status: verified.

`etag`, `content-type`, `cache-control`, `content-disposition`, `content-encoding`, `content-language`, `expires`,
`X-Amz-Meta-*`, `X-Amz-Tagging` (URL query form), `x-amz-storage-class` (absent for STANDARD), `x-amz-object-lock-mode`,
`x-amz-object-lock-retain-until-date`, `x-amz-object-lock-legal-hold`. Pending uploads may carry `x-{v}-multipart-checksum`
and `x-{v}-multipart-checksum-type`. Restore state uses the `x-amz-restore` family of header names (read only).

A metadata-only update adds and overwrites keys of one object version; it does not remove keys.

## Delete markers, free versions, tiered objects

Status: delete marker bytes verified; behaviour read only.

* A delete in a versioned bucket adds a delete marker with a new id. With versioning suspended, a marker with the zero id
  replaces the null version.
* With replication, the marker carries either the replica keys or the replication keys, plus purge status and reset keys.
  While a version purge is still pending for a target, the version is updated with the purge status instead of removed.
* Removing an object version removes its data directory unless another object version that uses a data directory shares it.
* Completing a transition sets the four transition keys and removes the inline marker.
* Removing or overwriting a transitioned version adds a **free version**, which remembers the remote copy still to be deleted:
  a delete-marker entry with a new id (the same on all drives), the removed version's modification time, flag 1, and
  `MetaSys` holding the free-version key plus copies of the tier, tier object and tier version id. Free versions are hidden
  from listings and removed when the remote copy has been deleted.
* Expiring a restored copy removes the restore keys and the local data directory if nothing else uses it.
* When no version is left, `xl.meta` and the empty parent directories below the bucket are removed.

## Reading older containers

Status: read only.

* Bytes 4..7 equal to ASCII `"1   "` mean version 1.0.
* 1.0: after the 8-byte header comes one map `{"Versions":[version body, ...]}`.
* 1.1: that map wrapped in a bin value, followed by the inline data.
* 1.2: bin value, then a MessagePack uint32 checksum (low 32 bits of XXH64), then inline data.
* Header version 1 is `[id, time, type, flags]`; version 2 is `[id, time, signature, type, flags]`.
* Older containers are re-sorted after loading, and written back as 1.3.
* Fix-ups: with metadata version below 2, replication and replica timestamps of delete markers are converted to RFC 3339
  nanosecond UTC form. With metadata version below 3, an S2-compressed object written by a release with `v` between
  1701471618 and 1730156418 has the seek index dropped for every part whose original size is 8 MiB or less.

## Legacy objects

Status: the embedded record and its signature verified against `vendor_compat_bytes`; the file handling read only.

### `xl.json`

JSON with: `version` (`"1.0.0"` or `"1.0.1"`), `format` (`"xl"`), `stat` {`size`, `modTime`, `name`, `dir`, `mode`}, `erasure`
{`algorithm` (`"klauspost/reedsolomon/vandermonde"`), `data`, `parity`, `blockSize` (10 MiB), `index`, `distribution`,
`checksum`: [{`name`: `"part.N"`, `algorithm`, `hash`: hex}]}, `{v}` {`release`}, `meta` (string map), `parts`
[{`etag`, `number`, `size`, `actualSize`, `modTime`, `index`, `crc`, `error`}], and optionally `versionId`, `dataDir`.

### Conversion

On the first rewrite of such an object, the record becomes a type 3 version inside `xl.meta` with version id `null` and data
directory `legacy`, and the part files move into `<object>/legacy/`.

### Embedded record (`V1Obj`)

A map in this order: `Version`, `Format`, `Stat` {`Size`, `ModTime`, `Name`, `Dir`, `Mode`}, `Erasure` {`Algorithm`,
`DataBlocks`, `ParityBlocks`, `BlockSize`, `Index`, `Distribution`, `Checksums` [{`PartNumber`, `Algorithm`, `Hash`}]},
`{V}` {`Release`}, `Meta`, `Parts` [part record as in document 04], `VersionID` (str), `DataDir` (str). The sample fixture
carries `Version` = `"1.0.2"`, so a reader of the embedded record should not insist on the two `xl.json` values.
