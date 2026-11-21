// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it } from 'vitest';
import groupDevs from '../fixtures/identity/group-devs.json';
import groupIdle from '../fixtures/identity/group-idle.json';
import userAlice from '../fixtures/identity/user-alice.json';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { GroupMemberships, nameChanges } from './group-memberships';

describe('nameChanges', () => {
  it('tells what to add and what to remove, each name once', () => {
    expect(nameChanges(['a', 'b'], ['b', 'c', 'c'])).toEqual({ added: ['c'], removed: ['a'] });
    expect(nameChanges([], [])).toEqual({ added: [], removed: [] });
  });
});

describe('GroupMemberships', () => {
  let api: FakeIdentityApi;
  let memberships: GroupMemberships;

  beforeEach(() => {
    api = new FakeIdentityApi();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [api.provider()] });
    memberships = TestBed.inject(GroupMemberships);
  });

  it('puts a user in exactly the wanted groups, one group at a time (alice is in devs and staff)', async () => {
    api.user.mockResolvedValue(bodyOf(userAlice));
    await memberships.setGroupsOfUser('alice', ['staff', 'ops']);
    expect(api.changeMembers.mock.calls).toEqual([
      ['ops', ['alice'], false],
      ['devs', ['alice'], true],
    ]);
  });

  it('does nothing for a user that is in the wanted groups already, or in none', async () => {
    api.user.mockResolvedValueOnce(bodyOf(userAlice)).mockResolvedValueOnce({});
    await memberships.setGroupsOfUser('alice', ['devs', 'staff']);
    await memberships.setGroupsOfUser('carol', []);
    expect(api.changeMembers).not.toHaveBeenCalled();
  });

  it('makes exactly the wanted users the members of a group, in one call for each direction (devs has alice and bob)', async () => {
    api.group.mockResolvedValue(bodyOf(groupDevs));
    await memberships.setMembersOfGroup('devs', ['bob', 'carol', 'dave']);
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['carol', 'dave'], false],
      ['devs', ['alice'], true],
    ]);
  });

  it('does nothing for a group that has the wanted members already', async () => {
    api.group.mockResolvedValueOnce(bodyOf(groupDevs)).mockResolvedValueOnce({ name: 'none' });
    await memberships.setMembersOfGroup('devs', ['alice', 'bob']);
    await memberships.setMembersOfGroup('none', []);
    expect(api.changeMembers).not.toHaveBeenCalled();
  });

  it('empties a group before it deletes it, because the server deletes only an empty group', async () => {
    api.group.mockResolvedValue(bodyOf(groupDevs));
    await memberships.removeGroup('devs');
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['alice', 'bob'], true],
      ['devs', [], true],
    ]);
  });

  it('deletes a group without members with the one call (recorded: the empty group idle)', async () => {
    api.group.mockResolvedValue(bodyOf(groupIdle));
    await memberships.removeGroup('idle');
    expect(api.changeMembers.mock.calls).toEqual([['idle', [], true]]);
    api.changeMembers.mockClear();
    api.group.mockResolvedValue({});
    await memberships.removeGroup('bare');
    expect(api.changeMembers.mock.calls).toEqual([['bare', [], true]]);
  });
});
