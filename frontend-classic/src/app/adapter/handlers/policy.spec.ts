// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import accountAdmin from '../fixtures/account-admin.json';
import entitiesNone from '../fixtures/identity/entities-none.json';
import entitiesPolicy from '../fixtures/identity/entities-policy.json';
import entitiesPolicyUser from '../fixtures/identity/entities-policy-user.json';
import policies from '../fixtures/identity/policies.json';
import policyPhotos from '../fixtures/identity/policy-photos.json';
import { ApiError } from '../signing/signed-http';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { policyRoutes } from './policy';

function handler(operation: string): Handler {
  return policyRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const api = new FakeIdentityApi();
  const { client, admin } = fakeServerClient({}, [api.provider()]);
  return { api, client, admin };
}

describe('ListPolicies and PolicyInfo', () => {
  it('lists the policies by name, each with its document as JSON text (recorded answer)', async () => {
    const { api, client } = setup();
    api.policies.mockResolvedValue(bodyOf(policies));
    const reply = (await handler('ListPolicies')(callOf(), client)) as { policies: { name: string; policy: string }[]; total: number };
    expect(reply.total).toBe(reply.policies.length);
    expect(reply.policies.map((policy) => policy.name)).toEqual([...reply.policies.map((policy) => policy.name)].sort((left, right) => left.localeCompare(right)));
    expect(reply.policies.map((policy) => policy.name)).toEqual(expect.arrayContaining(['readonly', 'readwrite', 'fx-photos']));
    expect(JSON.parse(reply.policies.find((policy) => policy.name === 'readwrite')?.policy ?? '')).toMatchObject({ Version: '2012-10-17' });
    expect(api.policies).toHaveBeenCalledWith(undefined);
  });

  it('shows one policy', async () => {
    const { api, client } = setup();
    api.policy.mockResolvedValue(bodyOf(policyPhotos));
    const reply = (await handler('PolicyInfo')(callOf({ params: { name: 'fx-photos' } }), client)) as { name: string; policy: string };
    expect(reply.name).toBe('fx-photos');
    expect(JSON.parse(reply.policy)).toEqual(bodyOf(policyPhotos));
  });
});

describe('AddPolicy', () => {
  it('sends the document to the server and answers with the policy as it was given', async () => {
    const { api, client } = setup();
    const text = JSON.stringify(bodyOf(policyPhotos));
    expect(await handler('AddPolicy')(callOf({ body: { name: 'mine', policy: text } }), client)).toEqual({ name: 'mine', policy: text });
    expect(api.putPolicy).toHaveBeenCalledWith('mine', bodyOf(policyPhotos));
  });

  it('refuses text that is not JSON and a blank policy without asking the server', async () => {
    const { api, client } = setup();
    await expect(handler('AddPolicy')(callOf({ body: { name: 'mine', policy: '{oops' } }), client)).rejects.toMatchObject({ status: 400 });
    await expect(handler('AddPolicy')(callOf({ body: { name: 'mine', policy: ' ' } }), client)).rejects.toEqual(new ApiError(400, 'The policy cannot be empty'));
    expect(api.putPolicy).not.toHaveBeenCalled();
  });
});

describe('RemovePolicy', () => {
  it('deletes the policy', async () => {
    const { api, client } = setup();
    expect(await handler('RemovePolicy')(callOf({ params: { name: 'mine' } }), client)).toBeUndefined();
    expect(api.removePolicy).toHaveBeenCalledWith('mine');
  });
});

describe('who has a policy', () => {
  it('lists the groups that have a policy, and none of the users (recorded answer: readonly is on the group devs)', async () => {
    const { api, client } = setup();
    api.policyEntities.mockResolvedValue(bodyOf(entitiesPolicy));
    expect(await handler('ListGroupsForPolicy')(callOf({ params: { policy: 'readonly' } }), client)).toEqual(['devs']);
    expect(await handler('ListUsersForPolicy')(callOf({ params: { policy: 'readonly' } }), client)).toEqual([]);
    expect(api.policyEntities).toHaveBeenCalledWith({ policy: 'readonly' });
  });

  it('lists the users that have a policy (recorded answer: fx-photos is on alice)', async () => {
    const { api, client } = setup();
    api.policyEntities.mockResolvedValue(bodyOf(entitiesPolicyUser));
    expect(await handler('ListUsersForPolicy')(callOf({ params: { policy: 'fx-photos' } }), client)).toEqual(['alice']);
    expect(await handler('ListGroupsForPolicy')(callOf({ params: { policy: 'fx-photos' } }), client)).toEqual([]);
  });

  it('lists nobody for a policy that nobody has (recorded answer has no entries)', async () => {
    const { api, client } = setup();
    api.policyEntities.mockResolvedValue(bodyOf(entitiesNone));
    expect(await handler('ListUsersForPolicy')(callOf({ params: { policy: 'writeonly' } }), client)).toEqual([]);
    expect(await handler('ListGroupsForPolicy')(callOf({ params: { policy: 'writeonly' } }), client)).toEqual([]);
  });
});

describe('SetPolicy and SetPolicyMultiple', () => {
  it('gives a user or a group exactly the named policies', async () => {
    const { api, client } = setup();
    await handler('SetPolicy')(callOf({ body: { entityName: 'alice', entityType: 'user', name: ['readonly', 'fx-photos'] } }), client);
    await handler('SetPolicy')(callOf({ body: { entityName: 'devs', entityType: 'group', name: [] } }), client);
    expect(api.setPolicies.mock.calls).toEqual([
      ['alice', false, ['readonly', 'fx-photos']],
      ['devs', true, []],
    ]);
  });

  it('gives the same policies to every named user and group', async () => {
    const { api, client } = setup();
    await handler('SetPolicyMultiple')(callOf({ body: { name: ['readonly'], users: ['alice', 'bob'], groups: ['devs'] } }), client);
    await handler('SetPolicyMultiple')(callOf({ body: {} }), client);
    expect(api.setPolicies.mock.calls).toEqual([
      ['alice', false, ['readonly']],
      ['bob', false, ['readonly']],
      ['devs', true, ['readonly']],
    ]);
  });
});

describe('the policy of a user', () => {
  it('shows what a user may do through its policies as one document', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue({ policyName: 'fx-photos' });
    api.policies.mockResolvedValue(bodyOf(policies));
    const reply = (await handler('GetSAUserPolicy')(callOf({ params: { name: 'alice' } }), client)) as { policy: string };
    expect(JSON.parse(reply.policy)).toMatchObject({ Version: '2012-10-17', Statement: [{ Effect: 'Allow' }] });
  });

  it('shows the policy of the signed in user as text (recorded account of the administrator)', async () => {
    const { client, admin } = setup();
    admin.account.mockResolvedValue(accountAdmin);
    expect(JSON.parse((await handler('GetUserPolicy')(callOf(), client)) as string)).toEqual(accountAdmin.Policy);
    admin.account.mockResolvedValue({});
    expect(await handler('GetUserPolicy')(callOf(), client)).toBe('{}');
  });
});
