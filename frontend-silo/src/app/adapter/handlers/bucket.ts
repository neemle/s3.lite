// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Bucket } from '../../api/models/bucket';
import { ListBucketsResponse } from '../../api/models/list-buckets-response';
import { AccountBucket } from '../admin-api';
import { Handler, Route } from '../console-call';
import { unsupported } from '../unsupported';

/** One bucket of `/api/v1/account` in the shape the console shows. */
export function bucketOf(entry: AccountBucket): Bucket {
  const { details, access } = entry;
  return {
    name: entry.name,
    size: entry.size ?? 0,
    objects: entry.objects ?? 0,
    creation_date: entry.created,
    rw_access: { read: access?.read ?? false, write: access?.write ?? false },
    details: details && {
      versioning: details.versioning,
      versioningSuspended: details.versioningSuspended,
      locking: details.locking,
      replication: details.replication,
      tags: details.tags ?? undefined,
      quota: details.quota?.quota ? { quota: details.quota.quota, type: 'hard' } : undefined,
    },
  };
}

/** The buckets of the account with their usage: one call for all of them. */
const listBuckets: Handler = async (_call, client): Promise<ListBucketsResponse> => {
  const account = await client.admin.account();
  const buckets = (account.Buckets ?? []).map(bucketOf);
  return { buckets, total: buckets.length };
};

/** The operations of the "bucket" tag of the console API. */
export const bucketRoutes: readonly Route[] = [
  unsupported('ListPoliciesWithBucket', 'GET', '/bucket-policy/{bucket}'),
  unsupported('ListUsersWithAccessToBucket', 'GET', '/bucket-users/{bucket}'),
  unsupported('DeleteAccessRuleWithBucket', 'DELETE', '/bucket/{bucket}/access-rules'),
  unsupported('ListAccessRulesWithBucket', 'GET', '/bucket/{bucket}/access-rules'),
  unsupported('SetAccessRuleWithBucket', 'PUT', '/bucket/{bucket}/access-rules'),
  { operation: 'ListBuckets', method: 'GET', pattern: '/buckets', handler: listBuckets },
  unsupported('MakeBucket', 'POST', '/buckets'),
  unsupported('SetMultiBucketReplication', 'POST', '/buckets-replication'),
  unsupported('DeleteAllReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-all-replication-rules'),
  unsupported('DeleteSelectedReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-selected-replication-rules'),
  unsupported('DisableBucketEncryption', 'POST', '/buckets/{bucket_name}/encryption/disable'),
  unsupported('EnableBucketEncryption', 'POST', '/buckets/{bucket_name}/encryption/enable'),
  unsupported('GetBucketEncryptionInfo', 'GET', '/buckets/{bucket_name}/encryption/info'),
  unsupported('ListBucketEvents', 'GET', '/buckets/{bucket_name}/events'),
  unsupported('CreateBucketEvent', 'POST', '/buckets/{bucket_name}/events'),
  unsupported('DeleteBucketEvent', 'DELETE', '/buckets/{bucket_name}/events/{arn}'),
  unsupported('GetBucketObjectLockingStatus', 'GET', '/buckets/{bucket_name}/object-locking'),
  unsupported('GetBucketReplication', 'GET', '/buckets/{bucket_name}/replication'),
  unsupported('DeleteBucketReplicationRule', 'DELETE', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('GetBucketReplicationRule', 'GET', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('UpdateMultiBucketReplication', 'PUT', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('GetBucketRetentionConfig', 'GET', '/buckets/{bucket_name}/retention'),
  unsupported('SetBucketRetentionConfig', 'PUT', '/buckets/{bucket_name}/retention'),
  unsupported('GetBucketRewind', 'GET', '/buckets/{bucket_name}/rewind/{date}'),
  unsupported('PutBucketTags', 'PUT', '/buckets/{bucket_name}/tags'),
  unsupported('GetBucketVersioning', 'GET', '/buckets/{bucket_name}/versioning'),
  unsupported('SetBucketVersioning', 'PUT', '/buckets/{bucket_name}/versioning'),
  unsupported('DeleteBucket', 'DELETE', '/buckets/{name}'),
  unsupported('BucketInfo', 'GET', '/buckets/{name}'),
  unsupported('GetBucketQuota', 'GET', '/buckets/{name}/quota'),
  unsupported('SetBucketQuota', 'PUT', '/buckets/{name}/quota'),
  unsupported('BucketSetPolicy', 'PUT', '/buckets/{name}/set-policy'),
  unsupported('GetMaxShareLinkExp', 'GET', '/buckets/max-share-exp'),
  unsupported('ListExternalBuckets', 'POST', '/list-external-buckets'),
  unsupported('ListRemoteBuckets', 'GET', '/remote-buckets'),
  unsupported('AddRemoteBucket', 'POST', '/remote-buckets'),
  unsupported('RemoteBucketDetails', 'GET', '/remote-buckets/{name}'),
  unsupported('DeleteRemoteBucket', 'DELETE', '/remote-buckets/{source-bucket-name}/{arn}'),
];
