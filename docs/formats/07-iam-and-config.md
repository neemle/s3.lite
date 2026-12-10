# Server configuration and IAM records

All records here are system objects (document 01) below `SYS/config/`.

## Encryption of configuration records

Status: verified (all three forms, with fixture volumes and vectors).

Applies to `config.json`, its history, and every IAM record.

**How a reader decides.** If the bytes are valid UTF-8 they are the plain record. Otherwise try the password form with the
root credential; then, if a KMS is configured, the KMS form with the current context, then with the older context.

**How a writer decides.** With a KMS, the KMS form. Without one, plain. The password form is only read.

### Record stream cipher

Used by both encrypted forms. An AEAD with 16-byte tag (AES-256-GCM or ChaCha20-Poly1305) and a 96-bit nonce made of an
8-byte stream nonce plus a little-endian u32 sequence number.

* `H` = AEAD tag of an empty plaintext, nonce with sequence 0, empty additional data.
* The plaintext is cut into fragments of 16384 bytes. Fragment i (starting at 1) is sealed with sequence i and additional data
  of 17 bytes: one flag byte, then `H`. The flag is `00`, and `80` for the last fragment.
* The last fragment holds 1 to 16384 bytes, or 0 bytes when the whole plaintext is empty. The output is the fragments (each
  with its tag) concatenated.

### KMS form

```
byte   01
u32    little-endian length of the JSON that follows (at most 1 MiB)
JSON   {"keyid":"<key name>","kmskey":"<base64 wrapped data key>","algorithm":"AES-256-GCM"|"ChaCha20-Poly1305",
        "nonce":"<base64, 8 bytes>"}
bytes  record stream cipher output under the data key
```

The KMS context is the one-entry map `{".{v}.sys": ".{v}.sys/<path below SYS>"}`; older records used
`{".{v}.sys": "<path below SYS>"}`. The wrapped data key format of the built-in key is in document 08.

### Password form

```
32 bytes  salt
1 byte    00 = Argon2id + AES-256-GCM; 01 = Argon2id + ChaCha20-Poly1305; 02 = PBKDF2 + AES-256-GCM
8 bytes   stream nonce
bytes     record stream cipher output
```

Key derivation (32-byte key): Argon2id with time 1, memory 65536 KiB, 4 lanes; or PBKDF2-HMAC-SHA-256 with 8192 iterations. The
password is `<root access key>:<root secret key>`.

## Server configuration

Status: record shapes verified; the meaning of the keys not described.

`SYS/config/config.json`:

```
{"<subsystem>":{"<target>":[{"key":"<name>","value":"<text>"},...]},...}
```

The default target is `_`. A subsystem with nothing stored may have `null` for its list. Unknown subsystems and keys must be
preserved. Environment variables override stored values and are never written into this record.

`SYS/config/history/<uuid>.kv`: the text of one configuration change as it was submitted, for example
`scanner speed=slow`.

A very old `config.json` has the form `{"version":"33","credential":{...},"region":...,...}`; it is converted to the current
form on load (read only; `reference_legacy/config_v33.json` and the legacy volume hold samples).

Notification and audit queues are directories named by the `queue_dir` values; they are ordinary paths chosen by the operator,
not part of the drive format (read only).

## IAM layout

Status: verified for the paths present in the fixtures; `policydb/sts-users` and `policydb/service-accounts` read only.

```
SYS/config/iam/format.json                      {"version":1}
SYS/config/iam/users/<access key>/identity.json
SYS/config/iam/service-accounts/<access key>/identity.json
SYS/config/iam/sts/<access key>/identity.json   temporary credentials
SYS/config/iam/groups/<group>/members.json
SYS/config/iam/policies/<policy>/policy.json
SYS/config/iam/policydb/users/<name>.json
SYS/config/iam/policydb/sts-users/<name>.json
SYS/config/iam/policydb/service-accounts/<name>.json
SYS/config/iam/policydb/groups/<name>.json
```

Names are used as path components as they are (external directory names with `=` and `,` included). A name with a component
too long for a file system cannot be stored.

## Identity record

Status: verified, except `deleted`.

Keys in order: `deleted` (only when true), `revokedBefore`, `expiresAt`, `version` (1), `credentials`, `updatedAt`.

`credentials`, in order, empty ones omitted except `expiration`: `accessKey`, `secretKey`, `sessionToken`, `expiration`,
`status` (`on` or `off`; older records `enabled`/`disabled` are accepted), `parentUser`, `groups` (array), `claims` (object),
`name`, `description`, `comment` (older name of description).

* A user has an expiration of the zero time. A service account without expiry has `1970-01-01T00:00:00Z`.
* Older records hold only `version`, `credentials` and no times.
* An empty `accessKey` is filled from the directory name.

### Tokens

Status: verified (algorithm and signing keys).

`sessionToken` is a JWT signed with HMAC-SHA-512 (`{"alg":"HS512","typ":"JWT"}`).

* Service account: signed with the **account's own secret key**. Claims: `accessKey`, `parent`, `sa-policy`
  (`inherited-policy` or `embedded-policy`) and for embedded policies `sessionPolicy` (base64 of the policy JSON).
* Temporary credential: signed with the **root secret key**, or with the secret key of the site replication service account
  when site replication is active. Claims include `accessKey`, `parent`, `exp`, optionally `sessionPolicy`.
* In the stored `claims` object a decoded copy may appear as `sessionPolicy-extracted`.
* The claim `{fork}ParentRevocation` (RFC 3339 nanosecond) records the parent's `revokedBefore` at issue time (read only). A
  child of a revoked parent is valid only when this claim is not earlier than the parent's `revokedBefore`.

The root account is never stored.

## Group record

Status: verified, except `deleted`.

Order: `revokedBefore`, `memberGrants` (map member to time; omitted when empty), `deleted` (only when true), `version` (1),
`status` (`enabled` or `disabled`), `members` (array), `updatedAt`.

## Policy record

Status: verified, including the bare older form.

`{"Version":1,"Policy":<policy document>,"CreateDate":<time>,"UpdateDate":<time>}`; a tombstone starts with `"deleted":true`.
An older record is the bare policy document (`{"Version":"2012-10-17",...}`) and must be accepted. The built-in policies are
not stored.

## Policy mapping record

Status: verified.

`{"version":1,"policy":"<name>[,<name>...]","updatedAt":<time>}`; a tombstone starts with `"deleted":true`; older records have
no `updatedAt`.

## Deletion tombstones and revocation

Status: read only (no fixture holds a deleted record).

A deletion does **not** remove the record. A tombstone is written at the same path:

* identity: `deleted` true, `credentials` reduced to `parentUser` (and the empty expiration), `revokedBefore` = the deletion
  time; a temporary credential also gets `expiresAt` (its expiry plus the allowed clock skew) and the record may be removed
  after that time;
* group: `deleted` true, `revokedBefore` = deletion time, members and grants removed;
* policy and mapping: `deleted` true with their update time.

Rules that keep this consistent:

* Loaders treat a tombstone as absent.
* `revokedBefore` never moves backwards when a record is rewritten.
* Every write has an update time strictly later than the stored one (add 1 ns if the clock is not ahead). Between sites, an
  event older than the stored record, or not newer than a stored tombstone, is ignored.
* A temporary credential's tombstone is never overwritten by a live record.
* A mapping is honoured only while its user or group is not deleted and the mapping is newer than the parent's
  `revokedBefore`.
