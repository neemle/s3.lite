// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import groupDevs from '../fixtures/identity/group-devs.json';
import groupOps from '../fixtures/identity/group-ops.json';
import groups from '../fixtures/identity/groups.json';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { groupRoutes } from './group';

function handler(operation: string): Handler {
  return groupRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const api = new FakeIdentityApi();
  const { client } = fakeServerClient({}, [api.provider()]);
  return { api, client };
}

describe('ListGroups and GroupInfo', () => {
  it('lists the names and counts them (recorded answer)', async () => {
    const { api, client } = setup();
    api.groups.mockResolvedValue(bodyOf(groups));
    expect(await handler('ListGroups')(callOf(), client)).toEqual({ groups: ['devs', 'idle', 'ops', 'staff'], total: 4 });
  });

  it('shows one group', async () => {
    const { api, client } = setup();
    api.group.mockResolvedValue(bodyOf(groupOps));
    expect(await handler('GroupInfo')(callOf({ params: { name: 'ops' } }), client)).toEqual({ name: 'ops', members: ['bob'], policy: '', status: 'disabled' });
  });
});

describe('AddGroup', () => {
  it('makes the group with its members; no members is a group without members', async () => {
    const { api, client } = setup();
    expect(await handler('AddGroup')(callOf({ body: { group: 'qa', members: ['alice'] } }), client)).toBeUndefined();
    await handler('AddGroup')(callOf({ body: { group: 'empty' } }), client);
    expect(api.changeMembers.mock.calls).toEqual([
      ['qa', ['alice'], false],
      ['empty', [], false],
    ]);
  });
});

describe('UpdateGroup', () => {
  it('sets the members, then the status when it differs, and shows the group', async () => {
    const { api, client } = setup();
    api.group.mockResolvedValue(bodyOf(groupDevs));
    await handler('UpdateGroup')(callOf({ params: { name: 'devs' }, body: { members: ['alice'], status: 'disabled' } }), client);
    expect(api.changeMembers.mock.calls).toEqual([['devs', ['bob'], true]]);
    expect(api.setGroupStatus).toHaveBeenCalledWith('devs', 'disabled');
  });

  it('leaves the status alone when it is the one the group has', async () => {
    const { api, client } = setup();
    api.group.mockResolvedValue(bodyOf(groupDevs));
    await handler('UpdateGroup')(callOf({ params: { name: 'devs' }, body: { status: 'enabled' } }), client);
    expect(api.setGroupStatus).not.toHaveBeenCalled();
    expect(api.changeMembers.mock.calls).toEqual([['devs', ['alice', 'bob'], true]]);
  });
});

describe('RemoveGroup', () => {
  it('deletes the group after its members are taken out', async () => {
    const { api, client } = setup();
    api.group.mockResolvedValue(bodyOf(groupDevs));
    expect(await handler('RemoveGroup')(callOf({ params: { name: 'devs' } }), client)).toBeUndefined();
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['alice', 'bob'], true],
      ['devs', [], true],
    ]);
  });
});
