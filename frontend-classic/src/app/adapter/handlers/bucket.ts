// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { ListBucketsResponse } from '../../api/models/list-buckets-response';
import { MakeBucketRequest } from '../../api/models/make-bucket-request';
import { MakeBucketsResponse } from '../../api/models/make-buckets-response';
import { MaxShareLinkExpResponse } from '../../api/models/max-share-link-exp-response';
import { Handler, Route } from '../console-call';
import { MAX_LINK_SECONDS } from '../signing/s3-object-api';
import { unsupported } from '../unsupported';
import { bucketOf, readBucket } from './bucket-info';
import { bucketAccessRoutes } from './bucket-access';
import { bucketSettingsRoutes } from './bucket-settings';
import { listPoliciesOf } from './policy';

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

const bucketInfo: Handler = (call, client) => readBucket(client, call.params['name']);

const getMaxShareLinkExp: Handler = (): Promise<MaxShareLinkExpResponse> => Promise.resolve({ exp: MAX_LINK_SECONDS });

/** The policies that give access to the bucket. */
const listPoliciesWithBucket: Handler = (call, client) => listPoliciesOf(client, call.params['bucket']);

/** The users that have access to the bucket. */
const listUsersWithAccessToBucket: Handler = async (call, client): Promise<string[]> => Object.keys(await client.identity.users(call.params['bucket']));

/** The operations of the "bucket" tag of the console API. */
export const bucketRoutes: readonly Route[] = [
  ...bucketAccessRoutes,
  ...bucketSettingsRoutes,
  { operation: 'ListPoliciesWithBucket', method: 'GET', pattern: '/bucket-policy/{bucket}', handler: listPoliciesWithBucket },
  { operation: 'ListUsersWithAccessToBucket', method: 'GET', pattern: '/bucket-users/{bucket}', handler: listUsersWithAccessToBucket },
  { operation: 'ListBuckets', method: 'GET', pattern: '/buckets', handler: listBuckets },
  { operation: 'MakeBucket', method: 'POST', pattern: '/buckets', handler: makeBucket },
  unsupported('SetMultiBucketReplication', 'POST', '/buckets-replication'),
  unsupported('DeleteAllReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-all-replication-rules'),
  unsupported('DeleteSelectedReplicationRules', 'DELETE', '/buckets/{bucket_name}/delete-selected-replication-rules'),
  unsupported('ListBucketEvents', 'GET', '/buckets/{bucket_name}/events'),
  unsupported('CreateBucketEvent', 'POST', '/buckets/{bucket_name}/events'),
  unsupported('DeleteBucketEvent', 'DELETE', '/buckets/{bucket_name}/events/{arn}'),
  unsupported('GetBucketReplication', 'GET', '/buckets/{bucket_name}/replication'),
  unsupported('DeleteBucketReplicationRule', 'DELETE', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('GetBucketReplicationRule', 'GET', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('UpdateMultiBucketReplication', 'PUT', '/buckets/{bucket_name}/replication/{rule_id}'),
  unsupported('GetBucketRewind', 'GET', '/buckets/{bucket_name}/rewind/{date}'),
  { operation: 'DeleteBucket', method: 'DELETE', pattern: '/buckets/{name}', handler: deleteBucket },
  { operation: 'BucketInfo', method: 'GET', pattern: '/buckets/{name}', handler: bucketInfo },
  { operation: 'GetMaxShareLinkExp', method: 'GET', pattern: '/buckets/max-share-exp', handler: getMaxShareLinkExp },
  unsupported('ListExternalBuckets', 'POST', '/list-external-buckets'),
  unsupported('ListRemoteBuckets', 'GET', '/remote-buckets'),
  unsupported('AddRemoteBucket', 'POST', '/remote-buckets'),
  unsupported('RemoteBucketDetails', 'GET', '/remote-buckets/{name}'),
  unsupported('DeleteRemoteBucket', 'DELETE', '/remote-buckets/{source-bucket-name}/{arn}'),
];
