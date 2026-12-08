# Erasure coding, shard files and checksums

## Distribution of shards over drives

Status: verified (user objects, system objects, pending uploads; including directory objects).

For a version with `n = data + parity` shards:

```
start = CRC32-IEEE(key) mod n
dist[i-1] = 1 + ((start + i) mod n)        for i = 1..n
```

`key` is `<bucket>/<encoded object name>`. For system objects the bucket is `.{v}.sys`. For a pending upload it is the
**target** bucket and object, not the upload path.

The drive at position `p` of the erasure set (0-based, from `format.json`) holds shard number `dist[p]`. Shard numbers are
1-based; numbers 1..data are data shards, the rest parity. That number is stored as `EcIndex`, and the whole array as
`EcDist`. A reader should trust the stored values.

## Reed-Solomon code

Status: verified for 2+2 (parity recomputed); other shapes follow from the construction, read only.

* Field GF(2^8) with reducing polynomial `0x11D`.
* Systematic matrix: build the Vandermonde matrix `V[r][c] = r^c` for rows `0..n-1` and columns `0..k-1` (k = data shards),
  then multiply it by the inverse of its top k-by-k square. Rows below the square produce the parity shards.
* `data + parity <= 256`.

## Blocks and shard sizes

Status: verified.

Each part is cut into blocks of `EcBSize` bytes (1048576 for current objects; 10485760 for legacy objects). Every block, also
the shorter last one, is split into k pieces of `ceil(len / k)` bytes, padded with zero bytes, and parity is computed over
those pieces.

```
shardSize            = ceil(blockSize / data)
shardFileSize(total) = (total div blockSize) * shardSize + ceil((total mod blockSize) / data)      (0 when total = 0)
```

`total` is the stored size of the part. To rebuild a part, concatenate the k data pieces of each block and cut the result to
the block's length.

## Bitrot protection

Status: the streaming form is verified; the whole-file forms are read only.

* Hash: HighwayHash-256 with the 32-byte key
  `4be734fa8e238acd263e83e6bb968552040f935da39f441497e09d1322de36a0`.
* Check of an implementation: start with an empty message; 32 times append `H(message)` to the message; the last 32 bytes
  appended must be `39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313`.

**Streaming form** (all current objects, part files and inline shards): for each block of this drive's shard, 32 bytes of
hash followed by the shard bytes of that block. The hash covers those shard bytes only. File size is
`ceil(shardFileSize / shardSize) * 32 + shardFileSize`. A zero-length shard is an empty file or value.

**Whole-file form** (legacy objects only): the part file is the raw shard; its checksum is in the legacy metadata under
`algorithm` `sha256`, `blake2b`, `highwayhash256`, or `highwayhash256S` (the last meaning the streaming form).

## Part files

Status: verified.

`<bucket>/<encoded object>/<data dir>/part.N`, where N is the part number from `PartNums`. A simple upload has one part,
number 1.

## ETags

Status: single-part verified; multipart form seen in fixtures, its formula read only.

* Single upload, not encrypted: lower-case hex MD5 of the original content (before compression).
* Multipart: hex MD5 of the concatenated binary MD5 values of the parts, followed by `-<number of parts>`. A part ETag that is
  not hex is concatenated as its text.
* Encrypted objects store a sealed form (document 08).

## Parity upgrade on write

Status: read only.

When drives are offline during a write and the storage class is optimised for availability (the default), parity is raised by
one per offline drive, up to half the set; the write fails when half or more (rounded up) are offline. The change is recorded
in `x-{v}-internal-erasure-upgraded`. The version records the parity actually used.
