// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { Handler } from '../console-call';
import { ReplicationRules } from '../replication/replication-rules';
import { ReplicationSetup } from '../replication/replication-setup';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketReplicationRoutes } from './bucket-replication';

function handler(operation: string): Handler {
  return bucketReplicationRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const rules = { list: vi.fn(), one: vi.fn(), edit: vi.fn().mockResolvedValue(undefined), remove: vi.fn().mockResolvedValue(undefined), removeAll: vi.fn().mockResolvedValue(undefined) };
  const replicationSetup = { apply: vi.fn() };
  const { client } = fakeServerClient({}, [
    { provide: ReplicationRules, useValue: rules },
    { provide: ReplicationSetup, useValue: replicationSetup },
  ]);
  return { rules, replicationSetup, client };
}

const params = { bucket_name: 'b', rule_id: 'r1' };

describe('the replication rules of a bucket', () => {
  it('lists the rules, and shows one', async () => {
    const { rules, client } = setup();
    rules.list.mockResolvedValue([{ id: 'r1' }]);
    rules.one.mockResolvedValue({ id: 'r1' });
    expect(await handler('GetBucketReplication')(callOf({ params }), client)).toEqual({ rules: [{ id: 'r1' }] });
    expect(await handler('GetBucketReplicationRule')(callOf({ params }), client)).toEqual({ id: 'r1' });
    expect(rules.one).toHaveBeenCalledWith('b', 'r1');
  });

  it('sets up replication for the pairs of buckets of the request and answers with each result', async () => {
    const { replicationSetup, client } = setup();
    replicationSetup.apply.mockResolvedValue({ replicationState: [] });
    const body = { bucketsRelation: [] };
    expect(await handler('SetMultiBucketReplication')(callOf({ body }), client)).toEqual({ replicationState: [] });
    expect(replicationSetup.apply).toHaveBeenCalledWith(body);
  });

  it('edits a rule', async () => {
    const { rules, client } = setup();
    expect(await handler('UpdateMultiBucketReplication')(callOf({ params, body: { priority: 4 } }), client)).toBeUndefined();
    expect(rules.edit).toHaveBeenCalledWith('b', 'r1', { priority: 4 });
  });

  it('deletes one rule, selected rules (none selected is none), or all of them', async () => {
    const { rules, client } = setup();
    expect(await handler('DeleteBucketReplicationRule')(callOf({ params }), client)).toBeUndefined();
    expect(rules.remove).toHaveBeenLastCalledWith('b', ['r1']);
    expect(await handler('DeleteSelectedReplicationRules')(callOf({ params, body: { rules: ['a', 'b'] } }), client)).toBeUndefined();
    expect(rules.remove).toHaveBeenLastCalledWith('b', ['a', 'b']);
    await handler('DeleteSelectedReplicationRules')(callOf({ params, body: {} }), client);
    expect(rules.remove).toHaveBeenLastCalledWith('b', []);
    expect(await handler('DeleteAllReplicationRules')(callOf({ params }), client)).toBeUndefined();
    expect(rules.removeAll).toHaveBeenCalledWith('b');
  });
});
