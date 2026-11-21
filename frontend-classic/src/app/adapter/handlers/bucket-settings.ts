// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { BucketEncryptionInfo } from '../../api/models/bucket-encryption-info';
import { BucketEncryptionRequest } from '../../api/models/bucket-encryption-request';
import { BucketObLockingResponse } from '../../api/models/bucket-ob-locking-response';
import { BucketQuota } from '../../api/models/bucket-quota';
import { BucketVersioningResponse } from '../../api/models/bucket-versioning-response';
import { GetBucketRetentionConfigBody } from '../../api/models/get-bucket-retention-config-body';
import { PutBucketRetentionRequest } from '../../api/models/put-bucket-retention-request';
import { PutBucketTagsRequest } from '../../api/models/put-bucket-tags-request';
import { SetBucketQuotaBody } from '../../api/models/set-bucket-quota-body';
import { SetBucketVersioningBody } from '../../api/models/set-bucket-versioning-body';
import { Handler, Route } from '../console-call';
import { ApiError } from '../signing/signed-http';
import { readBucket } from './bucket-info';

const getBucketVersioning: Handler = async (call, client): Promise<BucketVersioningResponse> => ({ status: await client.s3.versioning(call.params['bucket_name']) });

const setBucketVersioning: Handler = async (call, client) => {
  await client.s3.setVersioning(call.params['bucket_name'], (call.body as SetBucketVersioningBody).enabled ?? false);
  return undefined;
};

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

/** Sets the default retention of a bucket that was made with object lock. */
const setBucketRetentionConfig: Handler = async (call, client) => {
  const { mode, unit, validity } = call.body as PutBucketRetentionRequest;
  await client.s3.setObjectLock(call.params['bucket_name'], { mode: mode === 'compliance' ? 'COMPLIANCE' : 'GOVERNANCE', unit, validity });
  return undefined;
};

const getBucketQuota: Handler = async (call, client): Promise<BucketQuota> => {
  const bytes = await client.admin.bucketQuota(call.params['name']);
  return bytes ? { quota: bytes, type: 'hard' } : {};
};

/** Sets or removes the hard quota and answers with the bucket as it is now. */
const setBucketQuota: Handler = async (call, client) => {
  const { enabled, amount } = call.body as SetBucketQuotaBody;
  const name = call.params['name'];
  await client.admin.setBucketQuota(name, enabled ? (amount ?? 0) : 0);
  return readBucket(client, name);
};

/** The default encryption of a bucket; a bucket that has none answers 404. */
const getBucketEncryptionInfo: Handler = async (call, client): Promise<BucketEncryptionInfo> => {
  const encryption = await client.s3.encryption(call.params['bucket_name']);
  if (!encryption) {
    throw new ApiError(404, 'The bucket has no default encryption');
  }
  return { algorithm: encryption.algorithm, kmsMasterKeyID: encryption.keyId || undefined };
};

const enableBucketEncryption: Handler = async (call, client) => {
  const { encType, kmsKeyID } = call.body as BucketEncryptionRequest;
  const withKey = encType === 'sse-kms';
  await client.s3.setEncryption(call.params['bucket_name'], { algorithm: withKey ? 'aws:kms' : 'AES256', keyId: withKey ? (kmsKeyID ?? '') : '' });
  return undefined;
};

const disableBucketEncryption: Handler = async (call, client) => {
  await client.s3.deleteEncryption(call.params['bucket_name']);
  return undefined;
};

const putBucketTags: Handler = async (call, client) => {
  await client.s3.setTags(call.params['bucket_name'], ((call.body as PutBucketTagsRequest).tags ?? {}) as Record<string, string>);
  return undefined;
};

/** The settings of a bucket: versioning, retention, quota, encryption and tags. */
export const bucketSettingsRoutes: readonly Route[] = [
  { operation: 'GetBucketVersioning', method: 'GET', pattern: '/buckets/{bucket_name}/versioning', handler: getBucketVersioning },
  { operation: 'SetBucketVersioning', method: 'PUT', pattern: '/buckets/{bucket_name}/versioning', handler: setBucketVersioning },
  { operation: 'GetBucketObjectLockingStatus', method: 'GET', pattern: '/buckets/{bucket_name}/object-locking', handler: getBucketObjectLockingStatus },
  { operation: 'GetBucketRetentionConfig', method: 'GET', pattern: '/buckets/{bucket_name}/retention', handler: getBucketRetentionConfig },
  { operation: 'SetBucketRetentionConfig', method: 'PUT', pattern: '/buckets/{bucket_name}/retention', handler: setBucketRetentionConfig },
  { operation: 'GetBucketQuota', method: 'GET', pattern: '/buckets/{name}/quota', handler: getBucketQuota },
  { operation: 'SetBucketQuota', method: 'PUT', pattern: '/buckets/{name}/quota', handler: setBucketQuota },
  { operation: 'GetBucketEncryptionInfo', method: 'GET', pattern: '/buckets/{bucket_name}/encryption/info', handler: getBucketEncryptionInfo },
  { operation: 'EnableBucketEncryption', method: 'POST', pattern: '/buckets/{bucket_name}/encryption/enable', handler: enableBucketEncryption },
  { operation: 'DisableBucketEncryption', method: 'POST', pattern: '/buckets/{bucket_name}/encryption/disable', handler: disableBucketEncryption },
  { operation: 'PutBucketTags', method: 'PUT', pattern: '/buckets/{bucket_name}/tags', handler: putBucketTags },
];
