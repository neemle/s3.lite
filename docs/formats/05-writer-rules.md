# Rules a writer must keep

Status of this whole document: read only. Fixtures show finished states, not the order of operations.

The aim of every rule: after a crash at any point, each drive holds either the old state or the new state of an object, and a
set with enough drives can tell which one is current.

## Writing a new object version

Set level:

1. Choose parity and compute the distribution (documents 01, 03).
2. Send each drive its shard. Fewer than **write quorum** successful drives fails the request.
3. Take the exclusive lock on the object name and commit on every drive. Locks are held in memory by the cluster; nothing
   about them is stored.

Per drive:

1. Write shard files to `SYS/tmp/<uuid>/<data dir>/part.1` with exclusive creation, and flush them to the medium. (Inline
   objects skip this; their shard goes into `xl.meta`.)
2. Read the existing `xl.meta`. Convert an `xl.json` object first (move its parts to `legacy/`).
3. If the null version is being overwritten and was tiered, add a free version. If a version with the same id exists and its
   data directory is not shared, remember that directory as the old one and drop that version's inline entry. (Healing does
   not remember an old directory.)
4. Insert the new version (document 02).
5. Write the complete new `xl.meta` to `SYS/tmp/<uuid>/xl.meta` and flush it.
6. Rename the data directory into the object directory. (Healing moves an existing directory of that name to the trash first.)
7. If there is an old data directory, save the previous `xl.meta` bytes as `<object>/<old data dir>/xl.meta.bkp`, flushed.
8. Rename the new `xl.meta` over the object's `xl.meta`. **This is the commit point.** Data is always in place before the
   metadata that refers to it.
9. Remove the temporary directory. Optionally flush the file system.

Set level, after the commits:

* If fewer than write quorum drives committed, undo on those that did: remove the new version, restoring `xl.meta.bkp` where
  one was saved.
* Otherwise delete the old data directory (this also needs write quorum).
* If some drives failed but quorum held, queue the object for healing (document 09).

## Quorum

For a version with `d` data and `p` parity shards on `n = d + p` drives:

* read quorum = `d`;
* write quorum = `d`, plus 1 when `d = p`;
* a delete marker, and a zero-size object, use parity `n / 2`;
* a transitioned object's metadata uses at least `max(n - (n/2 + 1), p)` as parity;
* system objects are written with parity `n / 2`.

## Other mutations

| Operation | Rule |
|---|---|
| change metadata, add delete marker, remove a version | read, modify, write `xl.meta` to `SYS/tmp`, rename over the old one |
| create an upload record | written directly and flushed |
| delete data | rename into `SYS/tmp/.trash/<uuid>` and purge later; remove directly when the drive is full |
| remove the last version | delete `xl.meta`, then empty parent directories up to, not including, the bucket directory |
| create a bucket | create the directory on the drives; then store its settings record |
| delete a bucket | remove the directory and `SYS/buckets/<bucket>/`; with site replication also create the directory `SYS/buckets/.deleted/<bucket>` as a marker |
| save a system object | an ordinary object write; read-modify-write is done under a lock on a name derived from the record |
| save `format.json` | temporary file, then rename |

## Reading across drives

* At least half of the drives must answer without error.
* Determine the parity that applies: take each drive's parity (rules above) and use the most frequent one that is reported by
  at least `n - parity` drives (a result of 0 where the default parity is above 0 needs `n/2 + 1`). Read quorum is
  `n - parity`.
* The current version is the one on which at least read quorum drives agree: same modification time (or ETag), same legacy
  flag, same part numbers and sizes, same data and parity counts and distribution (for non-empty object versions), same
  transition fields, same encryption and compression. The data directory name need not match.
* Listing merges the version headers of all drives: two headers match when id, type and, where both have them, erasure counts
  are equal (for the null version also the modification time). A version is kept when at least quorum drives agree; versions
  are then ordered as in document 02.
* A drive that disagrees is healed from the quorum: its `xl.meta` and shards are rebuilt and committed by the same procedure,
  with the drive's own `EcIndex`. A version present on too few drives to ever reach quorum is a dangling remnant and may be
  removed.

## What a writer must not do

* Never modify a shard file or `xl.meta` in place.
* Never drop versions, metadata keys, inline entries or system objects it does not understand, except where a rule above says
  so.
* Never reorder the drives of a set or change `EcDist` of an existing version.
