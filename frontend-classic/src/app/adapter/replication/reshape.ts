// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { BucketReplicationRule } from '../../api/models/bucket-replication-rule';
import { CreateRemoteBucket } from '../../api/models/create-remote-bucket';
import { MultiBucketReplication } from '../../api/models/multi-bucket-replication';
import { MultiBucketReplicationEdit } from '../../api/models/multi-bucket-replication-edit';
import { RemoteBucket } from '../../api/models/remote-bucket';
import { ReplicationRule } from '../s3-xml/replication-xml';
import { TargetRecord } from './target-records';

const NANOSECONDS = 1_000_000_000;

/** The tags of the console, written `key=value&key=value`, as a record. */
export function tagsOf(text: string | undefined): Record<string, string> {
  return Object.fromEntries(new URLSearchParams(text ?? '').entries());
}

/** The tags of a rule in the form the console shows and edits. */
export function tagsText(tags: Readonly<Record<string, string>>): string {
  return new URLSearchParams(tags).toString();
}

/** The remote target a console request asks for: the address is a URL, the health check period is in seconds. */
export function targetOf(request: Pick<CreateRemoteBucket, 'accessKey' | 'secretKey' | 'targetURL' | 'region' | 'bandwidth' | 'healthCheckPeriod' | 'syncMode'>, sourceBucket: string, targetBucket: string): TargetRecord {
  const address = new URL(request.targetURL);
  return {
    sourcebucket: sourceBucket,
    endpoint: address.host,
    credentials: { accessKey: request.accessKey, secretKey: request.secretKey },
    targetbucket: targetBucket,
    secure: address.protocol === 'https:',
    type: 'replication',
    region: request.region || undefined,
    bandwidthlimit: request.bandwidth || undefined,
    replicationSync: request.syncMode === 'sync',
    healthCheckDuration: (request.healthCheckPeriod ?? 0) * NANOSECONDS || undefined,
  };
}

/** A remote target in the shape of the (cluster wide) remote bucket list of the old console. */
export function remoteBucketOf(target: TargetRecord, sourceBucket: string): RemoteBucket {
  return {
    accessKey: target.credentials?.accessKey ?? '',
    bandwidth: target.bandwidthlimit ?? 0,
    healthCheckPeriod: (target.healthCheckDuration ?? 0) / NANOSECONDS,
    remoteARN: target.arn ?? '',
    service: 'replication',
    sourceBucket,
    status: target.isOnline === false ? 'offline' : 'online',
    syncMode: target.replicationSync ? 'sync' : 'async',
    targetBucket: target.targetbucket,
    targetURL: `${target.secure ? 'https' : 'http'}://${target.endpoint}`,
  };
}

/** A rule of the replication document in the shape of the console; the destination is shown as the bucket of its target. */
export function consoleRuleOf(rule: ReplicationRule, target: TargetRecord | undefined): BucketReplicationRule {
  return {
    id: rule.id,
    priority: rule.priority,
    status: rule.enabled ? 'Enabled' : 'Disabled',
    prefix: rule.prefix,
    tags: tagsText(rule.tags),
    storageClass: rule.storageClass,
    destination: { bucket: target?.targetbucket ?? rule.destination },
    delete_marker_replication: rule.deleteMarkers,
    deletes_replication: rule.deletes,
    metadata_replication: rule.metadata,
    existingObjects: rule.existingObjects,
    bandwidth: String(target?.bandwidthlimit ?? 0),
    healthCheckPeriod: (target?.healthCheckDuration ?? 0) / NANOSECONDS,
    syncMode: target?.replicationSync ? 'sync' : 'async',
  };
}

/** The rule a new replication request makes for one target; the id is chosen by the caller. */
export function newRuleOf(request: MultiBucketReplication, id: string, arn: string): ReplicationRule {
  return {
    id,
    enabled: true,
    priority: request.priority ?? 1,
    prefix: request.prefix ?? '',
    tags: tagsOf(request.tags),
    destination: arn,
    storageClass: request.storageClass ?? '',
    deleteMarkers: request.replicateDeleteMarkers ?? false,
    deletes: request.replicateDeletes ?? false,
    metadata: request.replicateMetadata ?? false,
    existingObjects: request.replicateExistingObjects ?? false,
  };
}

/** The rule with what an edit changes; what the edit does not say stays as it was. */
export function editedRuleOf(rule: ReplicationRule, edit: MultiBucketReplicationEdit): ReplicationRule {
  return {
    ...rule,
    enabled: edit.ruleState ?? rule.enabled,
    priority: edit.priority ?? rule.priority,
    prefix: edit.prefix ?? rule.prefix,
    tags: edit.tags === undefined ? rule.tags : tagsOf(edit.tags),
    storageClass: edit.storageClass ?? rule.storageClass,
    deleteMarkers: edit.replicateDeleteMarkers ?? rule.deleteMarkers,
    deletes: edit.replicateDeletes ?? rule.deletes,
    metadata: edit.replicateMetadata ?? rule.metadata,
    existingObjects: edit.replicateExistingObjects ?? rule.existingObjects,
  };
}
