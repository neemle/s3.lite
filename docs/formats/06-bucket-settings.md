# Bucket settings

## Settings record

Status: partly verified. Container, keys and order were checked on fixture bytes; behaviour and the contents of the
individual XML and JSON documents are read only.

System object `SYS/buckets/<bucket>/.metadata.bin`: header (1, 1), then a MessagePack map of 27 entries in this order.

| Keys | Type |
|---|---|
| `Name` | str, the bucket name |
| `Created` | time |
| `LockEnabled` | bool (older form of object lock) |
| `PolicyConfigJSON`, `NotificationConfigXML`, `LifecycleConfigXML`, `ObjectLockConfigXML`, `VersioningConfigXML`, `EncryptionConfigXML`, `TaggingConfigXML`, `QuotaConfigJSON`, `ReplicationConfigXML`, `BucketTargetsConfigJSON`, `BucketTargetsConfigMetaJSON`, `CorsConfigXML` | bin; an unset document is `c4 00` |
| `PolicyConfigUpdatedAt`, `ObjectLockConfigUpdatedAt`, `EncryptionConfigUpdatedAt`, `TaggingConfigUpdatedAt`, `QuotaConfigUpdatedAt`, `ReplicationConfigUpdatedAt`, `VersioningConfigUpdatedAt`, `LifecycleConfigUpdatedAt`, `NotificationConfigUpdatedAt`, `BucketTargetsConfigUpdatedAt`, `BucketTargetsConfigMetaUpdatedAt`, `CorsConfigUpdatedAt` | time |

* The XML and JSON values are the documents of the public S3 interface (policy, notification, lifecycle, object lock,
  versioning, encryption, tagging, replication, CORS), stored as the bytes accepted.
* On load, a zero update time is taken as `Created`, except for CORS.
* Object lock forces versioning to enabled. The documents generated for that are
  `<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>`
  and
  `<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>`.
* Replication and notification documents refer to targets by ARN: `arn:{v}:replication:<region>:<id>:<bucket>` and
  `arn:{v}:sqs:<region>:<id>:<target type>`.
* Updates are read-modify-write of the whole record under a cluster lock named `buckets/<bucket>/metadata.lock` (a lock name,
  not a file).

## Quota document

Status: read only.

JSON `{"quota":n,"size":n,"rate":n,"requests":n,"quotatype":"hard"}`. `size` is the limit in bytes; `quota` is its older name;
`quotatype` is omitted when empty.

## Remote targets document

Status: read only.

`BucketTargetsConfigJSON` is `{"targets":[ ... ]}`. Each target has, in order: `sourcebucket`, `endpoint`, `credentials`
{`accessKey`, `secretKey`, `sessionToken`, `expiration`}, `targetbucket`, `secure`, `path`, `api`, `arn`, `type`
(`replication`), `region`, `bandwidthlimit`, `replicationSync`, `storageclass`, `healthCheckDuration` (nanoseconds),
`disableProxy`, `resetBeforeDate`, `resetID`, `totalDowntime`, `lastOnline`, `isOnline`, `latency` {`curr`, `avg`, `max`},
`deploymentID`, `edge`, `edgeSyncBeforeExpiry`, `offlineCount`. Empty `path`, `api`, `arn`, `region`, `storageclass`,
`resetID`, `deploymentID`, and zero `bandwidthlimit` and `healthCheckDuration`, are omitted.

When a KMS is configured, the document is not stored in clear:

* it is encrypted with a random object key in the stream form of document 08 (DARE 2.0);
* the object key is sealed as for SSE-S3, with domain `SSE-S3`, the bucket name and an empty object name, under a data key from
  the KMS whose context is `{"<bucket>":"<bucket>","bucket-targets.json":"bucket-targets.json"}`;
* `BucketTargetsConfigMetaJSON` is a JSON string map of the SSE-S3 internal metadata keys of document 08 that carry that
  sealing.

## Older per-file settings

Status: read only.

Before the single record, each setting was its own system object under `SYS/buckets/<bucket>/`:
`object-lock-enabled.json` (content `{"x-amz-bucket-object-lock-enabled":true}`), `policy.json`, `notification.xml`,
`lifecycle.xml`, `quota.json`, `bucket-encryption.xml`, `tagging.xml`, `replication.xml`, `bucket-targets.json`,
`object-lock.xml`. When found they are folded into `.metadata.bin`, which is saved, and then the old objects are deleted.
