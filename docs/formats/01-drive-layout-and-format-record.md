# Drive layout and format record

Placeholders and encodings: [README.md](README.md). `SYS/` is the system volume `.{v}.sys` at the root of a drive.

## Drive tree

Status: verified for the entries present in the fixtures; entries marked (r) are read only.

```
<drive>/
  <bucket>/                            one directory per bucket
    <object path>/xl.meta              object metadata, all versions
    <object path>/<data dir>/part.N    shard files; <data dir> is a UUID
    <object path>/xl.json              (r) legacy metadata, with legacy/part.N after conversion
  .{v}.sys/
    format.json                        drive identity (plain file, one copy per drive)
    buckets/                           per-bucket settings and background state
    config/                            server configuration, IAM, tiers, site replication
    multipart/                         pending multipart uploads
    tmp/                               work area; tmp/.trash/ holds deleted data until purged
    pool.bin                           pool list and decommission state
    rebalance.bin                      rebalance state
    batch-jobs/                        (r) batch jobs
```

* A bucket exists when its directory exists. There is no separate bucket list.
* An object name maps to a directory path below the bucket, split at `/`.
* A **directory object** (name ending in `/`) is stored with the final `/` replaced by the suffix `__XLDIR__`: the object
  `a/b/` is the directory `a/b__XLDIR__/`. Wherever these documents say "encoded object name", this substitution has been
  applied.
* A directory is an object when it holds `xl.meta` (or `xl.json`). Otherwise it is only a prefix.
* Everything stored under `SYS/` that is described as a "system object" is an ordinary erasure-coded object whose bucket is
  `.{v}.sys` and whose object name is the path below it. It has `xl.meta` like any object. It is written with parity equal
  to half the drives of the set (2+2 on four drives), carries `etag` and `content-type` metadata, and small ones are inline.
  Plain files (not erasure objects) are: `format.json`, the healing tracker, the heal retry list, the replication retry
  files, and everything under `tmp/`.
* On start the original renames `SYS/tmp` to `SYS/tmp-old/<uuid>`, recreates `SYS/tmp/.trash`, and deletes the old tree in
  the background. Nothing in `tmp` or `tmp-old` is data.

## format.json

Status: version 3 verified; older versions and checks read only.

`SYS/format.json` is compact JSON with keys in this order:

```
{"version":"1","format":"xl","id":"<deployment UUID>","xl":{"version":"3","this":"<drive UUID>",
 "sets":[["<uuid>",...],...],"distributionAlgo":"SIPMOD+PARITY"}}
```

(one line on disk, no line break).

| Key | Meaning |
|---|---|
| `version` | always the string `"1"` |
| `format` | `"xl"`; `"xl-single"` when a set has exactly one drive |
| `id` | deployment id, identical on every drive of every pool |
| `xl.version` | `"3"` |
| `xl.this` | the identity of this drive; it occurs once in `sets` |
| `xl.sets` | the drives of the pool grouped into erasure sets; identical on every drive of the pool |
| `xl.distributionAlgo` | how an object picks its set |

Rules:

* The number of drives equals sets times set size. The set size of an existing pool never changes.
* A drive's position is the position of its `this` value in `sets`, not its path or command-line order.
* `ffffffff-ffff-ffff-ffff-ffffffffffff` stands for a drive that is offline or unknown.
* The layout is trusted when drives agree: the formats are grouped by total drive count, and the most common count must be
  reported by at least half of the drives.
* A single-set format whose `this` is empty is completed by position.
* Saving: write the full record to a new file named by a fresh UUID in `SYS/`, then rename it to `format.json`. When a
  blank drive is given the identity of a lost one, a healing tracker is created on it as well (document 09).

### Older versions

Status: read only.

* Version `"1"`: `"xl":{"version":"1","drive":"<uuid>","jbod":["<uuid>",...]}`. Converted to version 2 with a single set equal
  to `jbod`, `this` = `drive`, `distributionAlgo` = `"CRCMOD"`.
* Version `"2"`: same shape as version 3. Converted by changing `xl.version` to `"3"`; at that moment the old
  `SYS/multipart` tree is moved to the trash, because its layout differs.
* `distributionAlgo` may be `"CRCMOD"`, `"SIPMOD"` or `"SIPMOD+PARITY"`. The value found is kept.

## Selecting the erasure set

Status: read only (the fixtures have a single set).

Input is the encoded object name **without** the bucket.

* `SIPMOD` and `SIPMOD+PARITY`: SipHash-2-4 with a 128-bit key taken from the 16 bytes of the deployment id (k0 = bytes 0..7
  and k1 = bytes 8..15, each read little-endian). Set index = hash modulo number of sets.
* `CRCMOD`: CRC-32 (IEEE) of the name modulo number of sets.

With several pools, each pool has its own `format.json` sets under the same deployment id, and an object lives in one pool.
Which pool receives a new object is a placement decision, not part of the format; a reader looks in all pools.

## Parity and storage class

Status: the 2+2 and 1+0 results are verified; the rules are read only.

Default parity by drives per set: 1 drive 0; 2 or 3 drives 1; 4 or 5 drives 2; 6 or 7 drives 3; 8 or more 4. The standard and
reduced-redundancy classes can be configured (`storage_class` subsystem, values of the form `EC:n`). A request with
`x-amz-storage-class: REDUCED_REDUNDANCY` uses the reduced parity, anything else the standard parity. The chosen data and
parity counts are recorded in every object version, so a reader never needs the configuration.
