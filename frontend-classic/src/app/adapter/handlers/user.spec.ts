// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import saListAlice from '../fixtures/identity/sa-list-alice.json';
import userAlice from '../fixtures/identity/user-alice.json';
import userBob from '../fixtures/identity/user-bob.json';
import users from '../fixtures/identity/users.json';
import { ApiError } from '../signing/signed-http';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { userRoutes } from './user';

function handler(operation: string): Handler {
  return userRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const api = new FakeIdentityApi();
  const { client } = fakeServerClient({}, [api.provider()]);
  return { api, client };
}

describe('ListUsers', () => {
  it('shows every user with its groups, policies and status (recorded answer)', async () => {
    const { api, client } = setup();
    api.users.mockResolvedValue(bodyOf(users));
    expect(await handler('ListUsers')(callOf(), client)).toEqual({
      users: [
        { accessKey: 'alice', memberOf: ['devs', 'staff'], policy: ['readwrite', 'fx-photos'], status: 'enabled', hasPolicy: true },
        { accessKey: 'bob', memberOf: ['devs', 'ops'], policy: [], status: 'enabled', hasPolicy: false },
        { accessKey: 'carol', memberOf: [], policy: [], status: 'disabled', hasPolicy: false },
      ],
    });
  });
});

describe('GetUserInfo', () => {
  it('shows one user', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userBob));
    expect(await handler('GetUserInfo')(callOf({ params: { name: 'bob' } }), client)).toMatchObject({ accessKey: 'bob', memberOf: ['devs', 'ops'] });
    expect(api.user).toHaveBeenCalledWith('bob');
  });
});

describe('AddUser', () => {
  const body = { accessKey: 'dave', secretKey: 'davesecret123', groups: ['devs', 'ops'], policies: ['readonly'] };

  it('makes the user, then puts it in its groups and gives it its policies', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userAlice));
    expect(await handler('AddUser')(callOf({ body }), client)).toMatchObject({ accessKey: 'dave' });
    expect(api.putUser).toHaveBeenCalledWith('dave', 'davesecret123', 'enabled');
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['dave'], false],
      ['ops', ['dave'], false],
    ]);
    expect(api.setPolicies).toHaveBeenCalledWith('dave', false, ['readonly']);
  });

  it('makes a user without groups and policies with one call', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue({});
    await handler('AddUser')(callOf({ body: { accessKey: 'eve', secretKey: 'evesecret1234' } }), client);
    await handler('AddUser')(callOf({ body: { accessKey: 'fay', secretKey: 'faysecret1234', groups: [], policies: [] } }), client);
    expect(api.changeMembers).not.toHaveBeenCalled();
    expect(api.setPolicies).not.toHaveBeenCalled();
  });

  it('takes the user back when a group or a policy cannot be given, and says what went wrong', async () => {
    const { api, client } = setup();
    api.changeMembers.mockRejectedValue(new ApiError(404, 'The specified group does not exist'));
    await expect(handler('AddUser')(callOf({ body }), client)).rejects.toMatchObject({ status: 404 });
    expect(api.removeUser).toHaveBeenCalledWith('dave');
    api.removeUser.mockRejectedValue(new Error('gone already'));
    api.changeMembers.mockResolvedValue(undefined);
    api.setPolicies.mockRejectedValue(new ApiError(400, 'bad policy'));
    await expect(handler('AddUser')(callOf({ body }), client)).rejects.toMatchObject({ message: 'bad policy' });
  });
});

describe('UpdateUserInfo', () => {
  it('sets the status when it differs and the groups, and shows the user', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userAlice));
    await handler('UpdateUserInfo')(callOf({ params: { name: 'alice' }, body: { status: 'disabled', groups: ['devs'] } }), client);
    expect(api.setUserStatus).toHaveBeenCalledWith('alice', 'disabled');
    expect(api.changeMembers.mock.calls).toEqual([['staff', ['alice'], true]]);
  });

  it('leaves the status alone when it is the one the user has', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userAlice));
    await handler('UpdateUserInfo')(callOf({ params: { name: 'alice' }, body: { status: 'enabled' } }), client);
    expect(api.setUserStatus).not.toHaveBeenCalled();
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['alice'], true],
      ['staff', ['alice'], true],
    ]);
  });
});

describe('UpdateUserGroups', () => {
  it('puts the user in exactly the given groups', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userAlice));
    await handler('UpdateUserGroups')(callOf({ params: { name: 'alice' }, body: { groups: ['devs', 'staff', 'ops'] } }), client);
    expect(api.changeMembers.mock.calls).toEqual([['ops', ['alice'], false]]);
    await handler('UpdateUserGroups')(callOf({ params: { name: 'alice' }, body: {} }), client);
    expect(api.changeMembers).toHaveBeenCalledTimes(3);
  });
});

describe('BulkUpdateUsersGroups', () => {
  it('adds every user to every group with one call for each group', async () => {
    const { api, client } = setup();
    expect(await handler('BulkUpdateUsersGroups')(callOf({ body: { users: ['alice', 'bob'], groups: ['devs', 'ops'] } }), client)).toBeUndefined();
    expect(api.changeMembers.mock.calls).toEqual([
      ['devs', ['alice', 'bob'], false],
      ['ops', ['alice', 'bob'], false],
    ]);
  });
});

describe('RemoveUser', () => {
  it('deletes the user', async () => {
    const { api, client } = setup();
    expect(await handler('RemoveUser')(callOf({ params: { name: 'bob' } }), client)).toBeUndefined();
    expect(api.removeUser).toHaveBeenCalledWith('bob');
  });
});

describe('CheckUserServiceAccounts', () => {
  it('lists the users that have access keys, with how many (recorded answer)', async () => {
    const { api, client } = setup();
    api.serviceAccounts.mockImplementation((user: string) => Promise.resolve(user === 'alice' ? bodyOf<{ accounts: unknown[] }>(saListAlice).accounts : []));
    expect(await handler('CheckUserServiceAccounts')(callOf({ body: ['alice', 'bob'] }), client)).toEqual({ hasSA: true, userServiceAccountList: [{ userName: 'alice', numSAs: 2 }] });
    expect(await handler('CheckUserServiceAccounts')(callOf({ body: ['bob'] }), client)).toEqual({ hasSA: false, userServiceAccountList: [] });
  });
});

describe('access keys of a user', () => {
  it('lists the keys of the user as rows', async () => {
    const { api, client } = setup();
    api.serviceAccounts.mockResolvedValue(bodyOf<{ accounts: unknown[] }>(saListAlice).accounts);
    const rows = (await handler('ListAUserServiceAccounts')(callOf({ params: { name: 'alice' } }), client)) as { accessKey: string }[];
    expect(rows.map((row) => row.accessKey)).toEqual(['fxkeyalice0002', 'fxkeyalice0001']);
    expect(api.serviceAccounts).toHaveBeenCalledWith('alice');
  });

  it('makes a key for the user, with generated keys or with the ones of the form', async () => {
    const { api, client } = setup();
    api.addServiceAccount.mockResolvedValue({ accessKey: 'K', secretKey: 'S', expiration: '1970-01-01T00:00:00Z' });
    expect(await handler('CreateAUserServiceAccount')(callOf({ params: { name: 'alice' }, body: { name: 'job' } }), client)).toEqual({ accessKey: 'K', secretKey: 'S' });
    await handler('CreateServiceAccountCredentials')(callOf({ params: { name: 'alice' }, body: { accessKey: 'mine', secretKey: 'minesecret1' } }), client);
    expect(api.addServiceAccount.mock.calls.map(([request]) => request)).toEqual([
      expect.objectContaining({ targetUser: 'alice', name: 'job', accessKey: undefined }),
      expect.objectContaining({ targetUser: 'alice', accessKey: 'mine', secretKey: 'minesecret1' }),
    ]);
  });
});
