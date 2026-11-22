// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { BucketReplicationResponse } from '../../api/models/bucket-replication-response';
import { BucketReplicationRuleList } from '../../api/models/bucket-replication-rule-list';
import { MultiBucketReplication } from '../../api/models/multi-bucket-replication';
import { MultiBucketReplicationEdit } from '../../api/models/multi-bucket-replication-edit';
import { Handler, Route } from '../console-call';

const getBucketReplication: Handler = async (call, client): Promise<BucketReplicationResponse> => ({ rules: await client.replication.list(call.params['bucket_name']) });

const getBucketReplicationRule: Handler = (call, client) => client.replication.one(call.params['bucket_name'], call.params['rule_id']);

const setMultiBucketReplication: Handler = (call, client) => client.replicationSetup.apply(call.body as MultiBucketReplication);

const updateMultiBucketReplication: Handler = async (call, client) => {
  await client.replication.edit(call.params['bucket_name'], call.params['rule_id'], call.body as MultiBucketReplicationEdit);
  return undefined;
};

const deleteBucketReplicationRule: Handler = async (call, client) => {
  await client.replication.remove(call.params['bucket_name'], [call.params['rule_id']]);
  return undefined;
};

const deleteAllReplicationRules: Handler = async (call, client) => {
  await client.replication.removeAll(call.params['bucket_name']);
  return undefined;
};

const deleteSelectedReplicationRules: Handler = async (call, client) => {
  await client.replication.remove(call.params['bucket_name'], (call.body as BucketReplicationRuleList).rules ?? []);
  return undefined;
};

/** The replication rules of a bucket and the setup of new ones. */
export const bucketReplicationRoutes: readonly Route[] = [
  { operation: 'SetMultiBucketReplication', method: 'POST', pattern: '/buckets-replication', handler: setMultiBucketReplication },
  { operation: 'DeleteAllReplicationRules', method: 'DELETE', pattern: '/buckets/{bucket_name}/delete-all-replication-rules', handler: deleteAllReplicationRules },
  { operation: 'DeleteSelectedReplicationRules', method: 'DELETE', pattern: '/buckets/{bucket_name}/delete-selected-replication-rules', handler: deleteSelectedReplicationRules },
  { operation: 'GetBucketReplication', method: 'GET', pattern: '/buckets/{bucket_name}/replication', handler: getBucketReplication },
  { operation: 'DeleteBucketReplicationRule', method: 'DELETE', pattern: '/buckets/{bucket_name}/replication/{rule_id}', handler: deleteBucketReplicationRule },
  { operation: 'GetBucketReplicationRule', method: 'GET', pattern: '/buckets/{bucket_name}/replication/{rule_id}', handler: getBucketReplicationRule },
  { operation: 'UpdateMultiBucketReplication', method: 'PUT', pattern: '/buckets/{bucket_name}/replication/{rule_id}', handler: updateMultiBucketReplication },
];
