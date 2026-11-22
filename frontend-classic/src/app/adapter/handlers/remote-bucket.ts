// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { CreateRemoteBucket } from '../../api/models/create-remote-bucket';
import { ListRemoteBucketsResponse } from '../../api/models/list-remote-buckets-response';
import { RemoteBucket } from '../../api/models/remote-bucket';
import { Handler, Route } from '../console-call';
import { remoteBucketOf, targetOf } from '../replication/reshape';
import { ApiError } from '../signing/signed-http';

/** The old console listed the remote targets of the whole cluster; here they belong to a bucket, so every bucket is asked. */
const listRemoteBuckets: Handler = async (_call, client): Promise<ListRemoteBucketsResponse> => {
  const account = await client.admin.account();
  const perBucket = await Promise.all((account.Buckets ?? []).map(async (bucket) => (await client.admin.replicationTargets(bucket.name)).map((target) => remoteBucketOf(target, bucket.name))));
  const buckets: RemoteBucket[] = perBucket.flat();
  return { buckets, total: buckets.length };
};

const addRemoteBucket: Handler = async (call, client) => {
  const request = call.body as CreateRemoteBucket;
  await client.admin.setReplicationTarget(request.sourceBucket, targetOf(request, request.sourceBucket, request.targetBucket));
  return undefined;
};

/** The first remote target of the bucket with this name. */
const remoteBucketDetails: Handler = async (call, client): Promise<RemoteBucket> => {
  const name = call.params['name'];
  const [first] = await client.admin.replicationTargets(name);
  if (!first) {
    throw new ApiError(404, 'The bucket has no remote target');
  }
  return remoteBucketOf(first, name);
};

const deleteRemoteBucket: Handler = async (call, client) => {
  await client.admin.removeReplicationTarget(call.params['source-bucket-name'], call.params['arn']);
  return undefined;
};

/** The remote targets of the buckets. */
export const remoteBucketRoutes: readonly Route[] = [
  { operation: 'ListRemoteBuckets', method: 'GET', pattern: '/remote-buckets', handler: listRemoteBuckets },
  { operation: 'AddRemoteBucket', method: 'POST', pattern: '/remote-buckets', handler: addRemoteBucket },
  { operation: 'RemoteBucketDetails', method: 'GET', pattern: '/remote-buckets/{name}', handler: remoteBucketDetails },
  { operation: 'DeleteRemoteBucket', method: 'DELETE', pattern: '/remote-buckets/{source-bucket-name}/{arn}', handler: deleteRemoteBucket },
];
