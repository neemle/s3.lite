# Taking over a volume of another server: operator notes (DOS-199)

`VENDOR_COMPAT=<name>` makes s3.lite read and keep a volume that a server of that name wrote. The rule behind it: the name
selects only what is **persisted**. Everything on the wire (headers, error codes, routes, metric names, ARNs a client sees)
uses the product's own names whatever the profile is.

## What the profile names on disk

| Stored thing | Spelling under `VENDOR_COMPAT=<name>` |
| --- | --- |
| system volume of every drive | `.<name>.sys` (a drive that holds only `.s3lite.sys` keeps it; drives holding both stop the server) |
| internal object metadata keys | `x-<name>-internal-*` (`S3LITE_INTERNAL_META_PREFIX=s3lite` asks for the product's own) |
| user metadata keys | `x-<name>-meta-*` on the volume `.<name>.sys`, whatever `S3LITE_INTERNAL_META_PREFIX` asks for the internal keys; on the native volume `.s3lite.sys` (see the first row) they are `x-s3lite-meta-*`. Clients still send and receive `x-s3lite-meta-*` and `x-amz-meta-*`. Only these two spellings are translated, not the spelling of any other name |
| replication and tiering state, legacy reset marks | `<name>` spellings; the legacy reset mark is `X-<Name>-Replication-Reset-Status` (on the native volume `X-S3lite-Replication-Reset-Status`; either is read, neither is ever sent to a client) |
| reserved bucket | the name inside the volume that is open: `.minio.sys` reserves `minio`, the native `.s3lite.sys` reserves `s3lite`, also under a profile that fell back to it; the other name is an ordinary bucket. The control-plane route root `/s3lite` is a wire name |
| configuration object | written back with the sub-systems this server does not have left as they were; a zero-byte `config/config.json` is not overwritten (the save fails and names the object) |

## Environment and KMS mapping

- Variables are read as `S3LITE_*` (the older `SILO_*` prefix is still read and logged by name). Variables of the other
  server's prefix are **not read at all**: `<NAME>_*` has no effect.
- Root credentials: `S3LITE_ROOT_USER` and `S3LITE_ROOT_PASSWORD` (or the `_FILE` forms). If only the retired
  `<NAME>_ROOT_USER`, `<NAME>_ROOT_PASSWORD`, `<NAME>_ACCESS_KEY`, `<NAME>_SECRET_KEY` (or `_FILE`) names, or the retired
  `<NAME>_CONFIG_ENV_FILE` pointer, are set and no supported source gave a credential (environment, `_FILE`, the
  `S3LITE_CONFIG_ENV_FILE` file, the YAML configuration), the server **refuses to start** and names them and the supported
  setting; it never falls back to the built-in root credential and never opens the file a retired pointer names. A pair the
  supported sources do give is used, whatever retired names are also set. The message carries names only.
- KMS: rename `<NAME>_KMS_SECRET_KEY` to `S3LITE_KMS_SECRET_KEY` (`_FILE` likewise) and `<NAME>_KMS_KES_*` to
  `S3LITE_KMS_KES_*`; the key material must be the same, since the stored configuration is sealed with it. The seal is bound to
  the path of the config object under the system volume, so the system volume must not change.
- `~/.<name>` is no longer a fallback for the config directory.
- Metric names that carried the old language runtime's name now use neutral names; dashboards must follow.

## What stays in the stored spelling on the wire (known, deliberate)

- Replication ARNs (`arn:<name>:replication::...`) are identifiers stored in bucket targets and in object replication status,
  and a client echoes them in replication configuration. Admin responses return them as stored.
- The peer call that reads a version's `xl.meta` (ReadXL) carries the raw bytes: internal and user metadata keys are in the
  disk spelling between peers. All peers of a cluster must therefore run the same profile; bootstrap compares `VENDOR_COMPAT`,
  the resolved system volume and the internal metadata prefix on every node, always, and a node that differs does not join.
- A user bucket named like the route root (`s3lite`) on a volume of another server is listed and served. **Limit, path style
  only:** the control surfaces claim a request by the path prefix, for every method (`/s3lite/health*`, `/s3lite/v2/metrics/`,
  `/s3lite/prometheus/metrics*`, `/s3lite/metrics/v3*`, `/s3lite/peer*`, `/s3lite/storage*`, `/s3lite/grid/`), so a key of that
  bucket that begins with one of these strings (for example `health/x`, `healthy`, `peer-list`) cannot be reached in path
  style. Addressed as a virtual host (`s3lite.<domain>` with `<domain>` among the configured domains) every key is reached:
  on such a volume only the name that volume reserves (`minio.<domain>`) is the server. Matching the control routes by their
  exact path and method would lift the limit; it is a change of the routing and is not part of this release.
- The user metadata keys of a version are translated for the two spellings that exist (the product's and the one of the name
  the server runs with). When a volume holds both for one key (for example `x-minio-meta-a` and `x-s3lite-meta-a`) the key
  that already has the logical spelling keeps it, among the others the smallest key takes a free one and the rest stay as
  stored: no value is lost, and what is shown does not depend on the order of the entries.

## Rollback and its limits

- The volume stays in the other server's format: it can be handed back. This was exercised with the compatibility bed
  (write, take over, continue, hand back, take over again) on single and erasure layouts, with and without a KMS.
- What the other server never wrote is not removed on hand back; the configuration keeps its sub-systems and the other
  server's unknown ones. Deletion tombstones are written the way this server writes them (open question DOS-273).
- After objects, configuration or IAM have been changed by this server under a profile, rolling back means stopping every
  node and starting the other server on all of them.
- **Batch jobs are the exception to "written the way the original writes it".** A job submitted through this server (the
  admin start path always records the submitter) is stored with the product's own envelope in front of the document; the
  original reads a MessagePack map from the first byte and cannot load such a job. Before a hand back every batch job this
  server holds as pending (queued or running) must finish or be cancelled. Jobs the original wrote are read and kept as they
  are. Only the stored job of a pending job is affected; objects, configuration and IAM are not.

## What the compatibility bed accepts

`scripts/compat_bed/run.sh` lets the original and this server take turns on the same drives (write, take over, continue, hand
back, take over again). Every read after a turn is compared with what the last writer showed, and the bed **fails** on any
difference that is not in `scripts/compat_bed/known.py`. The accepted ones, with the reader and the look they belong to:

| Reader and look | Path | Why |
| --- | --- | --- |
| original, hand back and second take over (`4-handback`, `5-again`) | `/admin/user/doomed-*`, `/admin/svc/SVCDOOMED*`, `/admin/users/...` of the same names | DOS-273: a user or service account this server deleted is a deletion tombstone written the way this server writes it; the original shows it as a disabled user |
| original, take over of what this server wrote (`2-takeover`) | `/buckets/cfg/settings/cors/*` | the original has no bucket CORS document: the one this server wrote stays on the volume and is not read |

The structural comparison of two fresh volumes (`*-structure-diff.json`) is informational: it lists what each server writes
on empty drives and is not a pass or fail criterion.

## No rolling upgrade across this boundary

Wire names between nodes changed (logical metadata keys in storage calls, neutral metric names, headers), and bootstrap refuses
a node whose profile, system volume or metadata prefix differs. Stop **all** nodes, then start all of them on the new build.

## Versioning and cutover plan

DOS-199 has no canonical Speck, so the plan is recorded here and on the item.

**OWNER DECISION, open: the release version and the coordination.** No version number is assigned here. The owner decides
which release carries DOS-199 (a major or an equivalent breaking release) and where the migration notice and the list of
known consumers are linked from; this guide is the migration text to link. **OWNER DECISION, open: the consumer
inventory is INACCESSIBLE.** The container registry of the published image and the organisation's consumer list could not be
read from the development environment, so the consumers outside this repository (clients, dashboards, probes, deployment
files that use the old names) are not enumerated; the only consumers checked are the console and the smoke scripts of this
repository, and they are updated in the same change.

1. The release that contains DOS-199 is a breaking release for consumers of wire names (headers, error codes, metrics,
   environment variables of the retired prefix, bucket visibility of the reserved name on a native volume). It is announced
   as such.
2. Cutover per cluster: stop all nodes; rename environment variables and KMS settings as above; set `VENDOR_COMPAT=<name>` on
   every node; start all nodes; check the bootstrap log lines for the system directory and the metadata prefix.
3. Before the cutover take a copy of the system volume of one drive (rollback material), and verify a hand back on a copy.
