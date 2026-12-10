# Taking over a volume of another server: operator notes (DOS-199)

`VENDOR_COMPAT=<name>` makes s3.lite read and keep a volume that a server of that name wrote. The rule behind it: the name
selects only what is **persisted**. Everything on the wire (headers, error codes, routes, metric names, ARNs a client sees)
uses the product's own names whatever the profile is.

## What the profile names on disk

| Stored thing | Spelling under `VENDOR_COMPAT=<name>` |
| --- | --- |
| system volume of every drive | `.<name>.sys` (a drive that holds only `.s3lite.sys` keeps it; drives holding both stop the server) |
| internal object metadata keys | `x-<name>-internal-*` (`S3LITE_INTERNAL_META_PREFIX=s3lite` asks for the product's own) |
| user metadata keys | `x-<name>-meta-*`; clients still send and receive `x-s3lite-meta-*` and `x-amz-meta-*` |
| replication and tiering state, legacy reset marks | `<name>` spellings; the legacy reset mark is `X-<Name>-Replication-Reset-Status` |
| reserved bucket | `<name>` (not creatable); the control-plane route root `/s3lite` is a wire name and reserves nothing on the volume |
| configuration object | written back with the sub-systems this server does not have left as they were |

## Environment and KMS mapping

- Variables are read as `S3LITE_*` (the older `SILO_*` prefix is still read and logged by name). Variables of the other
  server's prefix are **not read at all**: `<NAME>_*` has no effect.
- Root credentials: `S3LITE_ROOT_USER` and `S3LITE_ROOT_PASSWORD` (or the `_FILE` forms). If only the retired
  `<NAME>_ROOT_USER`, `<NAME>_ROOT_PASSWORD`, `<NAME>_ACCESS_KEY`, `<NAME>_SECRET_KEY` (or `_FILE`) names are set, the server
  **refuses to start** and names them; it never falls back to the built-in root credential. The message carries names only.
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
- A user bucket named like the route root (`s3lite`) on a volume of another server is listed and served; only a key that
  begins with a control route of that root (`health/`, `v2/metrics/`, ...) is shadowed in path style.

## Rollback and its limits

- The volume stays in the other server's format: it can be handed back. This was exercised with the compatibility bed
  (write, take over, continue, hand back, take over again) on single and erasure layouts, with and without a KMS.
- What the other server never wrote is not removed on hand back; the configuration keeps its sub-systems and the other
  server's unknown ones. Deletion tombstones are written the way this server writes them (open question DOS-273).
- After objects, configuration or IAM have been changed by this server under a profile, rolling back means stopping every
  node and starting the other server on all of them.

## No rolling upgrade across this boundary

Wire names between nodes changed (logical metadata keys in storage calls, neutral metric names, headers), and bootstrap refuses
a node whose profile, system volume or metadata prefix differs. Stop **all** nodes, then start all of them on the new build.

## Versioning and cutover plan

DOS-199 has no canonical Speck, so the plan is recorded here and on the item.

1. The release that contains DOS-199 is a breaking release for consumers of wire names (headers, error codes, metrics,
   environment variables of the retired prefix). It is announced as such.
2. Cutover per cluster: stop all nodes; rename environment variables and KMS settings as above; set `VENDOR_COMPAT=<name>` on
   every node; start all nodes; check the bootstrap log lines for the system directory and the metadata prefix.
3. Before the cutover take a copy of the system volume of one drive (rollback material), and verify a hand back on a copy.
