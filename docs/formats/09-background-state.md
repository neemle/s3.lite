# Persisted state of background work

"System object" and "plain file" are as in document 01. "Header (F, V)" is the 4-byte header of [README.md](README.md).
All maps are written in the key order shown. Integer fields called "int" are signed, "uint" unsigned.

## Index

| Path below `SYS/` | Kind | Status |
|---|---|---|
| `buckets/.healing.bin` | plain file, per drive | read only |
| `buckets/.heal/mrf/list.bin` | plain file | verified |
| `buckets/.background-heal.json` | system object | verified |
| `buckets/.bloomcycle.bin` | system object | verified |
| `buckets/.usage.json` | system object | verified |
| `buckets/.usage-cache.bin`, `buckets/<bucket>/.usage-cache.bin` (each with `.bkp`) | system object | verified (version 8) |
| `pool.bin` | system object, a copy in every pool | verified |
| `rebalance.bin` | system object | verified |
| `config/tier-config.bin` | system object | verified |
| `config/site-replication/state.json` | system object | verified |
| `buckets/<bucket>/.replication/resync.bin` | system object | read only |
| `buckets/.replication/mrf/<node hash>.bin` | plain file | read only |
| `batch-jobs/<job id>`, `batch-jobs/reports/<job id>/<file>` | system object | read only |
| `buckets/<bucket>/.metacache/<uuid>/block-N.s2` | system object | rebuildable cache, not analysed |

The queue of pending remote-tier deletions is held in memory; what persists is the free version in `xl.meta` (document 02).

## Healing tracker

`buckets/.healing.bin` on the drive being healed. Plain MessagePack map, no header, 29 entries:

`ID` (str, drive UUID), `PoolIndex`, `SetIndex`, `DiskIndex` (int), `Path`, `Endpoint` (str), `Started`, `LastUpdate` (time),
`ObjectsTotalCount`, `ObjectsTotalSize`, `ItemsHealed`, `ItemsFailed`, `BytesDone`, `BytesFailed` (uint), `Bucket`, `Object`
(str, last position), `ResumeItemsHealed`, `ResumeItemsFailed`, `ResumeItemsSkipped`, `ResumeBytesDone`, `ResumeBytesFailed`,
`ResumeBytesSkipped` (uint), `QueuedBuckets`, `HealedBuckets` (array of str), `HealID` (str), `ItemsSkipped`, `BytesSkipped`,
`RetryAttempts` (uint), `Finished` (bool).

A tracker whose `ID` is neither empty nor the drive's own id is rejected.

## Heal retry list

`buckets/.heal/mrf/list.bin`, written at shutdown to one local drive: header (1, 1), then zero or more maps back to back (no
array around them):

`Bucket` (str), `Object` (str), `VersionID` (str), `Versions` (bin; concatenated 16-byte ids), `SetIndex`, `PoolIndex` (int),
`Queued` (time), `BitrotScan` (bool).

The reader consumes entries until the data ends.

## Background heal record

JSON `{"bitrotStartTime":<time>,"bitrotStartCycle":<n>,"currentScanMode":<n>}`; mode 0 unknown, 1 normal, 2 deep. Not kept on a
single-drive deployment.

## Scanner cycle

`buckets/.bloomcycle.bin`: u64 little-endian number of the next cycle, then a map `current` (uint), `next` (uint), `started`
(time), `cycleCompleted` (array of time). A file of exactly 8 bytes holds only the number.

## Usage summary

`buckets/.usage.json`: JSON with `lastUpdate`, `objectsCount`, `versionsCount`, `deleteMarkersCount`, `objectsTotalSize`,
`objectsReplicationInfo` (null or map), `bucketsCount`, `bucketsUsageInfo`: map bucket to
{`size`, `objectsPendingReplicationTotalSize`, `objectsFailedReplicationTotalSize`, `objectsReplicatedTotalSize`,
`objectsPendingReplicationCount`, `objectsFailedReplicationCount`, `objectsCount`, `objectsSizesHistogram`,
`objectsVersionsHistogram`, `versionsCount`, `deleteMarkersCount`, `objectReplicaTotalSize`, `objectReplicaCount`,
`objectsReplicationInfo`}. Optional further keys (read only): `capacity`, `usedCapacity`, `freeCapacity`, `bucketsSizes`,
`tierStats`.

## Usage cache

One version byte, then a Zstandard stream of a MessagePack map. Version written: 8. Version 9 is read the same way (it only
adds an entry key `hts`, ignored). Versions 2 to 7 are older layouts that are upgraded on read; version 1 is discarded. Those
older layouts are not described.

```
{"Info":{"Name":str,"NextCycle":uint,"LastUpdate":time,"SkipHealing":bool},
 "Cache":{<path>:entry,...}}
entry = {"ch":[child paths],"sz":int,"os":uint,"vs":uint,"dms":uint,"szs":[11 uint],"vh":[7 uint],
         "ats":{"ts":{<tier>:{"ts":uint,"nv":int,"no":int}}} (omitted when none),"c":bool}
```

The root entry's path is `/` in the cluster-wide cache and the bucket name in a bucket's cache; child paths are
`<bucket>/<prefix>`. Counts of an entry exclude its children. `c` marks a compacted entry (children folded in).

`szs` buckets, in order (bytes): `LESS_THAN_1024_B`; `BETWEEN_1024_B_AND_64_KB`; `BETWEEN_64_KB_AND_256_KB`;
`BETWEEN_256_KB_AND_512_KB`; `BETWEEN_512_KB_AND_1_MB`; `BETWEEN_1024B_AND_1_MB` (kept empty in the cache, computed as the sum
of the four finer ones in the summary); `BETWEEN_1_MB_AND_10_MB`; `BETWEEN_10_MB_AND_64_MB`; `BETWEEN_64_MB_AND_128_MB`;
`BETWEEN_128_MB_AND_512_MB`; `GREATER_THAN_512_MB`. Units are powers of 1024.

`vh` buckets (versions per object): `UNVERSIONED` (0), `SINGLE_VERSION` (1), `BETWEEN_2_AND_10` (2..9), `BETWEEN_10_AND_100`
(10..99), `BETWEEN_100_AND_1000`, `BETWEEN_1000_AND_10000`, `GREATER_THAN_10000`.

The main object is saved first, then the `.bkp` copy.

## Pool state

`pool.bin`: header (1, 1), then

```
{"v":1,"pls":[{"id":int,"cl":str,"lu":time,"dec":null|record},...]}
```

`cl` is the pool's command-line expression. The decommission record `dec`:

`st` (time, start), `ss` (int, free bytes at start), `ts` (int, total capacity), `cs` (int, current free bytes), `cmp`, `fl`,
`cnl` (bool: complete, failed, cancelled), `bkts` (array of str, queued), `dbkts` (array of str, done), `bkt`, `pfx`, `obj`
(str, position), `id`, `idf`, `bd`, `bf` (int: objects done, objects failed, bytes done, bytes failed).

The queues include the pseudo-buckets `.{v}.sys/config` and `.{v}.sys/buckets`. An empty file means no state. A record is saved
to every pool.

## Rebalance state

`rebalance.bin`: header (1, 1), then

```
{"stopTs":time,"id":str,"pf":float64,"rss":[pool stats, one per pool]}
pool stats = {"ifs":uint,"ic":uint,"bus":[str],"rbs":[str],"bu":str,"ob":str,"no":uint,"nv":uint,"bs":uint,"par":bool,
              "inf":{"startTs":time,"stopTs":time,"status":uint}}
```

`pf` is the target free fraction; `ifs`/`ic` free bytes and capacity at start; `bus`/`rbs` buckets to do and done; `bu`/`ob`
position; `no`, `nv`, `bs` objects, versions and bytes moved; `par` participating. Status: 0 none, 1 started, 2 completed,
3 stopped, 4 failed.

## Remote tiers

`config/tier-config.bin`: header (1, 2) (version 1 is also read), then `{"Tiers":{<name>:tier}}`.

```
tier  = {"Version":"v1","Type":int,"Name":str,"S3":null|s3,"Azure":null|azure,"GCS":null|gcs,"{Vx}":null|compatible}
```

Type: 1 S3, 2 Azure, 3 GCS, 4 the vendor-compatible kind. Field names of the sub-records:

* S3 (read only): `Endpoint`, `AccessKey`, `SecretKey`, `Bucket`, `Prefix`, `Region`, `StorageClass`, `AWSRole`,
  `AWSRoleWebIdentityTokenFile`, `AWSRoleARN`, `AWSRoleSessionName`, `AWSRoleDurationSeconds`.
* Azure (read only): `Endpoint`, `AccountName`, `AccountKey`, `Bucket`, `Prefix`, `Region`, `StorageClass`, `SPAuth`
  {`TenantID`, `ClientID`, `ClientSecret`}.
* GCS (read only): `Endpoint`, `Creds` (base64 of the credentials file), `Bucket`, `Prefix`, `Region`, `StorageClass`.
* Compatible (verified): `Endpoint`, `AccessKey`, `SecretKey`, `Bucket`, `Prefix`, `Region`.

With a KMS configured, the object is stored with SSE-S3 (document 08; bucket `.{v}.sys`, object `config/tier-config.bin`).

## Site replication state

JSON:

```
{"version":1,"srState":{"name":str,"peers":{<deployment id>:peer,...},"serviceAccountAccessKey":str,"updatedAt":time}}
peer = {"endpoint":str,"name":str,"deploymentID":str,"sync":""|"enable"|"disable",
        "defaultbandwidth":{"bandwidthLimitPerBucket":n,"set":bool,"updatedAt":time},
        "replicate-ilm-expiry":bool,"apiVersion":str (omitted when empty)}
```

Replication is active when `peers` is not empty. The service account is `site-replicator-0`.

## Bucket replication resync

`buckets/<bucket>/.replication/resync.bin`: header (1, 1), then
`{"v":1,"brs":{<target ARN>:target},"id":int,"lu":time}` with
`target = {"st":time,"lst":time,"id":str,"rdt":time,"rst":int,"fs":int,"frc":int,"rs":int,"rrc":int,"bkt":str,"obj":str}`
(start, last update, resync id, "resync objects before", status, failed bytes and count, replicated bytes and count,
position). Status: 0 none, 1 pending, 2 cancelled, 3 started, 4 completed, 5 failed.

## Replication retry file

`buckets/.replication/mrf/<hex SHA-256 of the node name>.bin`, where the node name is the node's own `host:port` as used
in the endpoints: header (1, 1), then `{"e":{<version id>:{"b":str,"o":str,"rc":int}},"v":1}`. The file is deleted after it
has been loaded; unreadable content is ignored.

## Batch jobs

### Definition: `batch-jobs/<job id>`

A MessagePack map, preceded by the 11 bytes `{FORK}-BATCH` followed by `02` when the record names a submitter. A different byte
after `{FORK}-BATCH` is an unsupported version and is rejected. Without a submitter there is no prefix.

```
{"ID":str,"User":str,"Started":time,"Replicate":null|replicate,"KeyRotate":null|rotate,"Expire":null|expire,
 "Submitter":null|{"v":int,"t":str,"ak":str,"pu":str,"ua":time,"rb":time,"bd":bin}}
replicate = {"APIVersion":str,"Flags":{"Filter":filter,"Notify":notify,"Retry":retry},
             "Target":{"Type":str,"Bucket":str,"Prefix":str,"Endpoint":str,"Path":str,"Creds":creds},
             "Source":{"Type":str,"Bucket":str,"Prefix":[str],"Endpoint":str,"Path":str,"Creds":creds,"Snowball":snowball}}
rotate    = {"APIVersion":str,"Flags":{"Filter":rfilter,"Notify":notify,"Retry":retry},"Bucket":str,"Prefix":str,
             "Encryption":{"Type":str,"Key":str,"Context":str}}
expire    = {"APIVersion":str,"Bucket":str,"Prefix":[str],"NotificationCfg":notify,"Retry":retry,"Rules":[rule]}
filter    = {"NewerThan":int,"OlderThan":int,"CreatedAfter":time,"CreatedBefore":time,"Tags":[kv],"Metadata":[kv]}
rfilter   = filter plus "KMSKeyID":str
rule      = {"OlderThan":int,"CreatedBefore":time|null,"Tags":[kv],"Metadata":[kv],
             "Size":{"UpperBound":int,"LowerBound":int},"Type":str,"Name":str,"Purge":{"RetainVersions":int}}
notify    = {"Endpoint":str,"Token":str}      retry = {"Attempts":int,"Delay":int}      kv = {"Key":str,"Value":str}
creds     = {"AccessKey":str,"SecretKey":str,"SessionToken":str}
snowball  = {"Disable":bool|null,"Batch":int|null,"InMemory":bool|null,"Compress":bool|null,"SmallerThan":str|null,
             "SkipErrs":bool|null}
```

Durations are nanoseconds. Resource `Type` is `{v}` or `s3`.

`bd` binds the record to the submitter's credential: 32 bytes, HMAC-SHA-256 keyed with the credential's secret key over
five strings in this order, each preceded by its length as a big-endian u64: the text `{fork} batch-job submitter v1`, the
job type, the access key, the parent user, the session token.

Because this layout was not checked against bytes, an implementation should keep unknown or unexpected fields and verify
against the original before writing definitions.

### Report: `batch-jobs/reports/<job id>/<file>`

File `batch-replicate.bin`, `batch-rotate.bin` or `batch-expire.bin`. Header (1, 1); the header version is 2 when the job names
a submitter. Then a map of 21 entries:

`v` (int, 1), `jid`, `jt` (str: `replicate`, `keyrotate`, `expire`), `st`, `lu` (time), `ra`, `at` (int: retry attempts,
attempts), `cmp`, `fld` (bool), `lbkt`, `lobj` (str, position), `ob`, `dm`, `obf`, `dmf`, `bt`, `bf`, `vsl`, `kr` (int: objects,
delete markers, failed objects, failed markers, bytes, failed bytes, versions skipped because locked, keys refused), `fr`,
`pr` (str: failure reason, pause reason).
