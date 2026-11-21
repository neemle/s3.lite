// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { Handler } from '../console-call';
import userCarol from '../fixtures/identity/user-carol.json';
import userRootSecret from '../fixtures/identity/user-root-secret.json';
import { describeError } from '../signing/signed-http';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { accountRoutes } from './account';

function handler(operation: string): Handler {
  return accountRoutes.find((route) => route.operation === operation)!.handler;
}

function setup(signedIn = true) {
  const api = new FakeIdentityApi();
  const { client } = fakeServerClient({}, [api.provider()]);
  if (signedIn) {
    client.credentials.signIn({ accessKey: 'alice', secretKey: 'alicesecret123', endpoint: '', region: 'us-east-1' });
  }
  return { api, client };
}

describe('AccountChangePassword', () => {
  it('sets the secret key of the signed in user and goes on with the new key', async () => {
    const { api, client } = setup();
    const call = callOf({ body: { current_secret_key: 'alicesecret123', new_secret_key: 'alicenewsecret1' } });
    expect(await handler('AccountChangePassword')(call, client)).toBeUndefined();
    expect(api.putUser).toHaveBeenCalledWith('alice', 'alicenewsecret1', 'enabled');
    expect(client.credentials.session()).toMatchObject({ accessKey: 'alice', secretKey: 'alicenewsecret1' });
  });

  it('refuses a wrong current key without asking the server', async () => {
    const { api, client } = setup();
    const call = callOf({ body: { current_secret_key: 'wrong', new_secret_key: 'alicenewsecret1' } });
    await expect(handler('AccountChangePassword')(call, client)).rejects.toMatchObject({ status: 400, message: 'The current secret key is not correct' });
    expect(api.putUser).not.toHaveBeenCalled();
  });

  it('answers 401 when nobody is signed in', async () => {
    const { client } = setup(false);
    await expect(handler('AccountChangePassword')(callOf({ body: {} }), client)).rejects.toMatchObject({ status: 401 });
  });

  it('keeps the session and tells why when the server refuses (recorded: the root user cannot be changed)', async () => {
    const { api, client } = setup();
    api.putUser.mockRejectedValue(describeError(userRootSecret.status, userRootSecret.body));
    const call = callOf({ body: { current_secret_key: 'alicesecret123', new_secret_key: 'alicenewsecret1' } });
    await expect(handler('AccountChangePassword')(call, client)).rejects.toMatchObject({ status: 403, message: 'Credential is not allowed to be same as admin access key' });
    expect(client.credentials.session()?.secretKey).toBe('alicesecret123');
  });
});

describe('ChangeUserPassword', () => {
  it('sets the secret key of a user and keeps its status (carol is disabled)', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue(bodyOf(userCarol));
    expect(await handler('ChangeUserPassword')(callOf({ body: { selectedUser: 'carol', newSecretKey: 'carolnewsecret1' } }), client)).toBeUndefined();
    expect(api.putUser).toHaveBeenCalledWith('carol', 'carolnewsecret1', 'disabled');
  });

  it('takes a user without a status for an enabled one', async () => {
    const { api, client } = setup();
    api.user.mockResolvedValue({});
    await handler('ChangeUserPassword')(callOf({ body: { selectedUser: 'x', newSecretKey: 'xsecret12345' } }), client);
    expect(api.putUser).toHaveBeenCalledWith('x', 'xsecret12345', 'enabled');
  });
});
