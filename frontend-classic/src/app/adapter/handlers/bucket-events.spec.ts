// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { Handler } from '../console-call';
import { BucketSubscriptions } from '../events/bucket-subscriptions';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketEventRoutes } from './bucket-events';

function handler(operation: string): Handler {
  return bucketEventRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const subscriptions = { list: vi.fn(), add: vi.fn().mockResolvedValue(undefined), remove: vi.fn().mockResolvedValue(undefined) };
  const { client } = fakeServerClient({}, [{ provide: BucketSubscriptions, useValue: subscriptions }]);
  return { subscriptions, client };
}

describe('the events of a bucket', () => {
  it('lists the subscriptions and counts them', async () => {
    const { subscriptions, client } = setup();
    subscriptions.list.mockResolvedValue([{ arn: 'a', events: ['put'] }]);
    expect(await handler('ListBucketEvents')(callOf({ params: { bucket_name: 'b' } }), client)).toEqual({ events: [{ arn: 'a', events: ['put'] }], total: 1 });
    expect(subscriptions.list).toHaveBeenCalledWith('b');
  });

  it('adds a subscription, and by default does not accept it twice', async () => {
    const { subscriptions, client } = setup();
    const configuration = { arn: 'a', events: ['put'] };
    expect(await handler('CreateBucketEvent')(callOf({ params: { bucket_name: 'b' }, body: { configuration, ignoreExisting: true } }), client)).toBeUndefined();
    await handler('CreateBucketEvent')(callOf({ params: { bucket_name: 'b' }, body: { configuration } }), client);
    expect(subscriptions.add.mock.calls).toEqual([
      ['b', configuration, true],
      ['b', configuration, false],
    ]);
  });

  it('removes a subscription by its ARN, events and filters', async () => {
    const { subscriptions, client } = setup();
    const body = { events: ['put'], prefix: 'p/', suffix: '' };
    expect(await handler('DeleteBucketEvent')(callOf({ params: { bucket_name: 'b', arn: 'arn:x' }, body }), client)).toBeUndefined();
    expect(subscriptions.remove).toHaveBeenCalledWith('b', 'arn:x', body);
  });
});
