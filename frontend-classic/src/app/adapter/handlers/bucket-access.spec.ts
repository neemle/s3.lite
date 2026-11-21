// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import policiesWithBucket from '../fixtures/identity/policies-with-bucket.json';
import usersWithBucket from '../fixtures/identity/users-with-bucket.json';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketRoutes } from './bucket';

function handler(operation: string): Handler {
  return bucketRoutes.find((route) => route.operation === operation)!.handler;
}

describe('who has access to a bucket', () => {
  it('lists the policies that give access to the bucket (recorded answer)', async () => {
    const api = new FakeIdentityApi();
    const { client } = fakeServerClient({}, [api.provider()]);
    api.policies.mockResolvedValue(bodyOf(policiesWithBucket));
    const reply = (await handler('ListPoliciesWithBucket')(callOf({ params: { bucket: 'photos' } }), client)) as { policies: { name: string }[]; total: number };
    expect(api.policies).toHaveBeenCalledWith('photos');
    expect(reply.total).toBe(reply.policies.length);
    expect(reply.policies.map((policy) => policy.name)).toContain('readwrite');
  });

  it('lists the users that have access to the bucket (recorded answer)', async () => {
    const api = new FakeIdentityApi();
    const { client } = fakeServerClient({}, [api.provider()]);
    api.users.mockResolvedValue(bodyOf(usersWithBucket));
    expect(await handler('ListUsersWithAccessToBucket')(callOf({ params: { bucket: 'photos' } }), client)).toEqual(Object.keys(bodyOf(usersWithBucket)));
    expect(api.users).toHaveBeenCalledWith('photos');
  });
});
