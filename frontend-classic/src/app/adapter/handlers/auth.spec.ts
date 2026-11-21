// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import accountAdmin from '../fixtures/account-admin.json';
import accountCustom from '../fixtures/account-custom.json';
import errorBadSecret from '../fixtures/error-bad-secret.json';
import ldapProviders from '../fixtures/ldap-providers.json';
import serverInfo from '../fixtures/server-info.json';
import { ApiError, describeError } from '../signing/signed-http';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { Route } from '../console-call';
import { authRoutes } from './auth';

function handlerOf(operation: string): Route['handler'] {
  const route = authRoutes.find((candidate) => candidate.operation === operation);
  if (!route) {
    throw new Error(`no route ${operation}`);
  }
  return route.handler;
}

const KEYS = { accessKey: 'admin', secretKey: 'adminadmin1234' };

describe('LoginDetail', () => {
  it('is local: the form, no single sign-on', async () => {
    const { client } = fakeServerClient();
    expect(await handlerOf('LoginDetail')(callOf(), client)).toEqual({
      loginStrategy: 'form',
      redirectRules: [],
      isK8S: false,
      animatedLogin: false,
    });
  });
});

describe('Login', () => {
  it('proves the key pair with a signed read of the account and keeps it for the tab', async () => {
    const { client, admin } = fakeServerClient();
    admin.account.mockResolvedValue(accountAdmin);
    expect(await handlerOf('Login')(callOf({ body: KEYS }), client)).toBeUndefined();
    expect(admin.account).toHaveBeenCalledTimes(1);
    expect(client.credentials.session()).toEqual({ ...KEYS, endpoint: '', region: 'us-east-1' });
  });

  it('answers 401 and keeps nothing when the server refuses the keys (recorded answer)', async () => {
    const { client, admin } = fakeServerClient();
    admin.account.mockRejectedValue(describeError(errorBadSecret.status, JSON.stringify(errorBadSecret.body)));
    await expect(handlerOf('Login')(callOf({ body: KEYS }), client)).rejects.toMatchObject({
      status: 401,
      message: 'Invalid login: the access key or the secret key is wrong',
    });
    expect(client.credentials.signedIn()).toBe(false);
  });

  it('answers 401 for a missing key or secret without asking the server', async () => {
    const { client, admin } = fakeServerClient();
    await expect(handlerOf('Login')(callOf({ body: { accessKey: 'admin' } }), client)).rejects.toMatchObject({ status: 401 });
    await expect(handlerOf('Login')(callOf(), client)).rejects.toMatchObject({ status: 401 });
    expect(admin.account).not.toHaveBeenCalled();
  });

  it('passes on any other failure of the server and signs out', async () => {
    const { client, admin } = fakeServerClient();
    admin.account.mockRejectedValueOnce(new ApiError(503, 'busy'));
    await expect(handlerOf('Login')(callOf({ body: KEYS }), client)).rejects.toMatchObject({ status: 503, message: 'busy' });
    admin.account.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await expect(handlerOf('Login')(callOf({ body: KEYS }), client)).rejects.toBeInstanceOf(TypeError);
    expect(client.credentials.signedIn()).toBe(false);
  });
});

describe('Logout', () => {
  it('is local: forgets the keys', async () => {
    const { client } = fakeServerClient();
    client.credentials.signIn({ ...KEYS, endpoint: '', region: 'us-east-1' });
    expect(await handlerOf('Logout')(callOf({ body: {} }), client)).toBeUndefined();
    expect(client.credentials.signedIn()).toBe(false);
  });
});

describe('SessionCheck', () => {
  const signIn = (client: ReturnType<typeof fakeServerClient>['client']) =>
    client.credentials.signIn({ ...KEYS, endpoint: 'http://server:9000', region: 'us-east-1' });

  it('answers 401 when nobody is signed in', async () => {
    const { client, admin } = fakeServerClient();
    await expect(handlerOf('SessionCheck')(callOf(), client)).rejects.toMatchObject({ status: 401, message: 'Not signed in' });
    expect(admin.account).not.toHaveBeenCalled();
  });

  it('gives the permissions of the policy, the endpoint and the features of the server', async () => {
    const { client, admin } = fakeServerClient({
      '/api/v1/kms/status': { status: 'ok' },
      '/api/v1/identity-providers/ldap': [{ type: 'ldap', name: '_', enabled: true }],
      '/api/v1/info': serverInfo,
    });
    signIn(client);
    admin.account.mockResolvedValue(accountAdmin);
    const session = (await handlerOf('SessionCheck')(callOf(), client)) as Record<string, unknown>;
    expect(session).toMatchObject({
      status: 'ok',
      operator: false,
      features: ['kms', 'ldap-idp'],
      serverEndPoint: 'http://server:9000',
      distributedMode: false,
    });
    expect((session['permissions'] as Record<string, string[]>)['console-ui']).toContain('admin:*');
  });

  it('has no optional feature when the server has none (recorded answers of a plain server)', async () => {
    const { client, admin } = fakeServerClient({
      '/api/v1/identity-providers/ldap': ldapProviders,
      '/api/v1/info': { ...serverInfo, servers: [...serverInfo.servers, ...serverInfo.servers] },
    });
    signIn(client);
    admin.account.mockResolvedValue(accountCustom);
    const session = (await handlerOf('SessionCheck')(callOf(), client)) as Record<string, unknown>;
    expect(session).toMatchObject({ features: [], distributedMode: true });
    expect(Object.keys(session['permissions'] as object)).toContain('arn:aws:s3:::alpha');
  });

  it('is not distributed when the server tells nothing about itself (a user who may not read it)', async () => {
    const { client, admin } = fakeServerClient({ '/api/v1/info': {} });
    signIn(client);
    admin.account.mockResolvedValue(accountCustom);
    expect(await handlerOf('SessionCheck')(callOf(), client)).toMatchObject({ distributedMode: false });
  });

  it('fails when the server refuses the account', async () => {
    const { client, admin } = fakeServerClient();
    signIn(client);
    admin.account.mockRejectedValue(new ApiError(403, 'Access Denied.'));
    await expect(handlerOf('SessionCheck')(callOf(), client)).rejects.toMatchObject({ status: 403 });
  });
});
