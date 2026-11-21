// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Bucket } from '../../api/models/bucket';
import { BucketObLockingResponse } from '../../api/models/bucket-ob-locking-response';
import { BucketVersioningResponse } from '../../api/models/bucket-versioning-response';
import { GetBucketRetentionConfigBody } from '../../api/models/get-bucket-retention-config-body';
import { ListBucketsResponse } from '../../api/models/list-buckets-response';
import { MakeBucketRequest } from '../../api/models/make-bucket-request';
import { MakeBucketsResponse } from '../../api/models/make-buckets-response';
import { MaxShareLinkExpResponse } from '../../api/models/max-share-link-exp-response';
import { AccountBucket } from '../admin-api';
import { Handler, Route } from '../console-call';
import { MAX_LINK_SECONDS } from '../signing/s3-object-api';
import { ApiError } from '../signing/signed-http';
import { unsupported } from '../unsupported';
import { listPoliciesOf } from './policy';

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

/** What the console asks for when it makes a bucket, done as the steps S3 and the admin API know. */
const makeBucket: Handler = async (call, client): Promise<MakeBucketsResponse> => {
  const { name, locking, versioning, quota, retention } = call.body as MakeBucketRequest;
  await client.s3.createBucket(name, locking ?? false);
  try {
    // A bucket with object lock is versioned from the start.
    if (versioning?.enabled && !locking) {
      await client.s3.setVersioning(name, true);
    }
    if (quota?.enabled && quota.amount) {
      await client.admin.setBucketQuota(name, quota.amount);
    }
    if (locking && retention) {
      await client.s3.setObjectLock(name, { mode: retention.mode === 'compliance' ? 'COMPLIANCE' : 'GOVERNANCE', unit: retention.unit, validity: retention.validity });
    }
  } catch (error) {
    // A bucket that is half made is worse than none: take it back, then tell what went wrong.
    await client.s3.deleteBucket(name).catch(() => undefined);
    throw error;
  }
  return { bucketName: name };
};

const deleteBucket: Handler = async (call, client) => {
  await client.s3.deleteBucket(call.params['name']);
  return undefined;
};

/** One bucket of the account; the access shows whether the bucket has a policy (the rules of it are read by the access screens). */
const bucketInfo: Handler = async (call, client): Promise<Bucket> => {
  const name = call.params['name'];
  const entry = (await client.admin.account()).Buckets?.find((bucket) => bucket.name === name);
  if (!entry) {
    throw new ApiError(404, 'The specified bucket does not exist', 'NoSuchBucket');
  }
  const policy = await client.s3.bucketPolicy(name).catch((error: unknown) => {
    if (error instanceof ApiError && error.status === 403) {
      return null;
    }
    throw error;
  });
  return { ...bucketOf(entry), access: policy ? 'CUSTOM' : 'PRIVATE', definition: policy ?? undefined };
};

const getBucketVersioning: Handler = async (call, client): Promise<BucketVersioningResponse> => ({ status: await client.s3.versioning(call.params['bucket_name']) });

const getBucketObjectLockingStatus: Handler = async (call, client): Promise<BucketObLockingResponse> => ({
  object_locking_enabled: (await client.s3.objectLock(call.params['bucket_name'])).enabled,
});

/** The default retention of a bucket; a bucket that has none answers 404 like the console backend did. */
const getBucketRetentionConfig: Handler = async (call, client): Promise<GetBucketRetentionConfigBody> => {
  const { retention } = await client.s3.objectLock(call.params['bucket_name']);
  if (!retention) {
    throw new ApiError(404, 'The bucket has no default retention');
  }
  return { mode: retention.mode === 'COMPLIANCE' ? 'compliance' : 'governance', unit: retention.unit, validity: retention.validity };
};

const getMaxShareLinkExp: Handler = (): Promise<MaxShareLinkExpResponse> => Promise.resolve({ exp: MAX_LINK_SECONDS });

/** The policies that give access to the bucket. */
const listPoliciesWithBucket: Handler = (call, client) => listPoliciesOf(client, call.params['bucket']);

/** The users that have access to the bucket. */
const listUsersWithAccessToBucket: Handler = async (call, client): Promise<string[]> => Object.keys(await client.identity.users(call.params['bucket']));

/** The operations of the "bucket" tag of the console API. */
export const bucketRoutes: readonly Route[] = [
  { operation: 'ListPoliciesWithBucket', method: 'GET', pattern: '/bucket-policy/{bucket}', handler: listPoliciesWithBucket },
  { operation: 'ListUsersWithAccessToBucket', method: 'GET', pattern: '/bucket-users/{bucket}', handler: listUsersWithAccessToBucket },
  unsupported('DeleteAccessRuleWithBucket', 'DELETE', '/bucket/{bucket}/access-rules'),
  unsupported('ListAccessRulesWithBucket', 'GET', '/bucket/{bucket}/access-rules'),
  unsupported('SetAccessRuleWithBucket', 'PUT', '/bucket/{bucket}/access-rules'),
  { operation: 'ListBuckets', method: 'GET', pattern: '/buckets', handler: listBuckets },
  { operation: 'MakeBucket', method: 'POST', pattern: '/buckets', handler: makeBucket },
  unsupported('SetMultiBucketReplication', 'POST', '/buckets-replication'),
  unsupported('DeleteAllReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-all-replication-rules'),
  unsupported('DeleteSelectedReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-selected-replication-rules'),
  unsupported('DisableBucketEncryption', 'POST', '/buckets/{bucket_name}/encryption/disable'),
  unsupported('EnableBucketEncryption', 'POST', '/buckets/{bucket_name}/encryption/enable'),
  unsupported('GetBucketEncryptionInfo', 'GET', '/buckets/{bucket_name}/encryption/info'),
  unsupported('ListBucketEvents', 'GET', '/buckets/{bucket_name}/events'),
  unsupported('CreateBucketEvent', 'POST', '/buckets/{bucket_name}/events'),
  unsupported('DeleteBucketEvent', 'DELETE', '/buckets/{bucket_name}/events/{arn}'),
  { operation: 'GetBucketObjectLockingStatus', method: 'GET', pattern: '/buckets/{bucket_name}/object-locking', handler: getBucketObjectLockingStatus },
  unsupported('GetBucketReplication', 'GET', '/buckets/{bucket_name}/replication'),
  unsupported('DeleteBucketReplicationRule', 'DELETE', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('GetBucketReplicationRule', 'GET', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('UpdateMultiBucketReplication', 'PUT', '/buckets/{bucket_name}/replication/{rule_id}'),
  { operation: 'GetBucketRetentionConfig', method: 'GET', pattern: '/buckets/{bucket_name}/retention', handler: getBucketRetentionConfig },
  unsupported('SetBucketRetentionConfig', 'PUT', '/buckets/{bucket_name}/retention'),
  unsupported('GetBucketRewind', 'GET', '/buckets/{bucket_name}/rewind/{date}'),
  unsupported('PutBucketTags', 'PUT', '/buckets/{bucket_name}/tags'),
  { operation: 'GetBucketVersioning', method: 'GET', pattern: '/buckets/{bucket_name}/versioning', handler: getBucketVersioning },
  unsupported('SetBucketVersioning', 'PUT', '/buckets/{bucket_name}/versioning'),
  { operation: 'DeleteBucket', method: 'DELETE', pattern: '/buckets/{name}', handler: deleteBucket },
  { operation: 'BucketInfo', method: 'GET', pattern: '/buckets/{name}', handler: bucketInfo },
  unsupported('GetBucketQuota', 'GET', '/buckets/{name}/quota'),
  unsupported('SetBucketQuota', 'PUT', '/buckets/{name}/quota'),
  unsupported('BucketSetPolicy', 'PUT', '/buckets/{name}/set-policy'),
  { operation: 'GetMaxShareLinkExp', method: 'GET', pattern: '/buckets/max-share-exp', handler: getMaxShareLinkExp },
  unsupported('ListExternalBuckets', 'POST', '/list-external-buckets'),
  unsupported('ListRemoteBuckets', 'GET', '/remote-buckets'),
  unsupported('AddRemoteBucket', 'POST', '/remote-buckets'),
  unsupported('RemoteBucketDetails', 'GET', '/remote-buckets/{name}'),
  unsupported('DeleteRemoteBucket', 'DELETE', '/remote-buckets/{source-bucket-name}/{arn}'),
];
