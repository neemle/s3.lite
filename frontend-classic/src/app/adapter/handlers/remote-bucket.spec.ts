// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { AdminApi } from '../admin-api';
import { Handler } from '../console-call';
import accountAdmin from '../fixtures/account-admin.json';
import targets from '../fixtures/replication/targets-list.json';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { remoteBucketRoutes } from './remote-bucket';

function handler(operation: string): Handler {
  return remoteBucketRoutes.find((route) => route.operation === operation)!.handler;
}

const recorded = JSON.parse(targets.body);

function setup() {
  const admin = {
    account: vi.fn().mockResolvedValue(accountAdmin),
    replicationTargets: vi.fn(),
    setReplicationTarget: vi.fn().mockResolvedValue('arn:new'),
    removeReplicationTarget: vi.fn().mockResolvedValue(undefined),
  };
  const { client } = fakeServerClient({}, [{ provide: AdminApi, useValue: admin }]);
  return { admin, client };
}

describe('the remote targets of the buckets', () => {
  it('lists the targets of every bucket of the account', async () => {
    const { admin, client } = setup();
    admin.replicationTargets.mockImplementation((bucket: string) => Promise.resolve(bucket === 'alpha' ? recorded : []));
    const reply = (await handler('ListRemoteBuckets')(callOf(), client)) as { buckets: { sourceBucket: string; targetBucket: string }[]; total: number };
    expect(reply.total).toBe(2);
    expect(reply.buckets.map((bucket) => [bucket.sourceBucket, bucket.targetBucket])).toEqual([
      ['alpha', 'fx-dst'],
      ['alpha', 'fx-loop-dst'],
    ]);
    expect(admin.replicationTargets).toHaveBeenCalledTimes(2);
  });

  it('lists nothing for an account without buckets', async () => {
    const { admin, client } = setup();
    admin.account.mockResolvedValue({});
    expect(await handler('ListRemoteBuckets')(callOf(), client)).toEqual({ buckets: [], total: 0 });
  });

  it('adds a target for the source bucket', async () => {
    const { admin, client } = setup();
    const body = { accessKey: 'AK', secretKey: 'SK', sourceBucket: 'src', targetBucket: 'dst', targetURL: 'https://s3.example.com' };
    expect(await handler('AddRemoteBucket')(callOf({ body }), client)).toBeUndefined();
    expect(admin.setReplicationTarget).toHaveBeenCalledWith('src', expect.objectContaining({ sourcebucket: 'src', targetbucket: 'dst', endpoint: 's3.example.com', secure: true }));
  });

  it('shows the first target of a bucket, and says so when it has none', async () => {
    const { admin, client } = setup();
    admin.replicationTargets.mockResolvedValueOnce(recorded).mockResolvedValueOnce([]);
    expect(await handler('RemoteBucketDetails')(callOf({ params: { name: 'alpha' } }), client)).toMatchObject({ sourceBucket: 'alpha', targetBucket: 'fx-dst' });
    await expect(handler('RemoteBucketDetails')(callOf({ params: { name: 'alpha' } }), client)).rejects.toMatchObject({ status: 404 });
  });

  it('removes a target by its ARN', async () => {
    const { admin, client } = setup();
    expect(await handler('DeleteRemoteBucket')(callOf({ params: { 'source-bucket-name': 'alpha', arn: 'arn:x' } }), client)).toBeUndefined();
    expect(admin.removeReplicationTarget).toHaveBeenCalledWith('alpha', 'arn:x');
  });
});
