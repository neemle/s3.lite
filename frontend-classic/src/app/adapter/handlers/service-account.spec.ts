// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import saCreateCustom from '../fixtures/identity/sa-create-custom.json';
import saInfo from '../fixtures/identity/sa-info.json';
import saInfoImplied from '../fixtures/identity/sa-info-implied.json';
import saListAlice from '../fixtures/identity/sa-list-alice.json';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { serviceAccountRoutes } from './service-account';

function handler(operation: string): Handler {
  return serviceAccountRoutes.find((route) => route.operation === operation)!.handler;
}

function setup() {
  const api = new FakeIdentityApi();
  const { client } = fakeServerClient({}, [api.provider()]);
  return { api, client };
}

describe('creating an access key for the signed in user', () => {
  it('asks for keys of the server with the generated variant and answers with the keys (recorded answer)', async () => {
    const { api, client } = setup();
    api.addServiceAccount.mockResolvedValue(bodyOf<{ credentials: object }>(saCreateCustom).credentials);
    const reply = await handler('CreateServiceAccount')(callOf({ body: { name: 'backup', description: 'nightly', policy: '{"Version":"2012-10-17"}', expiry: '2026-12-21T00:00:00Z' } }), client);
    expect(reply).toEqual({ accessKey: 'fxkeyalice0001', secretKey: 'fxsecretalice00001' });
    expect(api.addServiceAccount).toHaveBeenCalledWith({
      targetUser: undefined,
      accessKey: undefined,
      secretKey: undefined,
      name: 'backup',
      description: 'nightly',
      expiration: '2026-12-21T00:00:00Z',
      policy: { Version: '2012-10-17' },
    });
  });

  it('sends the keys of the form with the custom variant', async () => {
    const { api, client } = setup();
    api.addServiceAccount.mockResolvedValue({ accessKey: 'mine', secretKey: 'minesecret1' });
    await handler('CreateServiceAccountCreds')(callOf({ body: { accessKey: 'mine', secretKey: 'minesecret1' } }), client);
    expect(api.addServiceAccount).toHaveBeenCalledWith(expect.objectContaining({ accessKey: 'mine', secretKey: 'minesecret1' }));
  });
});

describe('the access keys of the signed in user', () => {
  it('lists them as rows (recorded answer)', async () => {
    const { api, client } = setup();
    api.serviceAccounts.mockResolvedValue(bodyOf<{ accounts: unknown[] }>(saListAlice).accounts);
    const rows = (await handler('ListUserServiceAccounts')(callOf(), client)) as { accessKey: string; accountStatus: string }[];
    expect(rows.map((row) => [row.accessKey, row.accountStatus])).toEqual([
      ['fxkeyalice0002', 'on'],
      ['fxkeyalice0001', 'on'],
    ]);
    expect(api.serviceAccounts).toHaveBeenCalledWith();
  });

  it('shows one key with its policy text (recorded answers: one with a policy of its own, one that inherits)', async () => {
    const { api, client } = setup();
    api.serviceAccount.mockResolvedValue(bodyOf(saInfo));
    expect(await handler('GetServiceAccount')(callOf({ params: { access_key: 'fxkeyalice0001' } }), client)).toMatchObject({ parentUser: 'alice', impliedPolicy: false, name: 'backup' });
    api.serviceAccount.mockResolvedValue(bodyOf(saInfoImplied));
    expect(await handler('GetServiceAccount')(callOf({ params: { access_key: 'fxkeyalice0002' } }), client)).toMatchObject({ impliedPolicy: true });
  });

  it('saves a key as the form says and keeps a key that inherits inheriting', async () => {
    const { api, client } = setup();
    api.serviceAccount.mockResolvedValue(bodyOf(saInfoImplied));
    const inheritedPolicy = (bodyOf<{ policy: string }>(saInfoImplied)).policy;
    expect(await handler('UpdateServiceAccount')(callOf({ params: { access_key: 'fxkeyalice0002' }, body: { policy: inheritedPolicy, status: 'off', name: 'renamed' } }), client)).toBeUndefined();
    expect(api.changeServiceAccount).toHaveBeenCalledWith('fxkeyalice0002', {
      newPolicy: undefined,
      newSecretKey: undefined,
      newStatus: 'off',
      newName: 'renamed',
      newDescription: undefined,
      newExpiration: '1970-01-01T00:00:00Z',
    });
  });

  it('deletes one key, or several one after the other', async () => {
    const { api, client } = setup();
    expect(await handler('DeleteServiceAccount')(callOf({ params: { access_key: 'a' } }), client)).toBeUndefined();
    expect(await handler('DeleteMultipleServiceAccounts')(callOf({ body: ['b', 'c'] }), client)).toBeUndefined();
    expect(api.removeServiceAccount.mock.calls).toEqual([['a'], ['b'], ['c']]);
  });
});
