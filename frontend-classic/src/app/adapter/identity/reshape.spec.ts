// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import groupDevs from '../fixtures/identity/group-devs.json';
import groupIdle from '../fixtures/identity/group-idle.json';
import policyPhotos from '../fixtures/identity/policy-photos.json';
import saCreateCustom from '../fixtures/identity/sa-create-custom.json';
import saInfo from '../fixtures/identity/sa-info.json';
import saListAlice from '../fixtures/identity/sa-list-alice.json';
import userAlice from '../fixtures/identity/user-alice.json';
import userBob from '../fixtures/identity/user-bob.json';
import userCarol from '../fixtures/identity/user-carol.json';
import { ApiError } from '../signing/signed-http';
import { bodyOf } from '../testing/fake-identity-api';
import { GroupRecord, ServiceAccountEntry, ServiceAccountRecord, UserRecord } from './identity-records';
import {
  NEVER_EXPIRES,
  credentialsOf,
  documentOf,
  expirationOf,
  groupOf,
  policyOf,
  serviceAccountChangeOf,
  serviceAccountCreationOf,
  serviceAccountOf,
  serviceAccountRowOf,
  splitNames,
  userOf,
} from './reshape';

describe('splitNames', () => {
  it('splits a list written with commas and drops blanks', () => {
    expect(splitNames('readwrite, fx-photos,,')).toEqual(['readwrite', 'fx-photos']);
    expect(splitNames('')).toEqual([]);
    expect(splitNames(undefined)).toEqual([]);
  });
});

describe('userOf', () => {
  it('shows the groups and the policies of a user (recorded answers)', () => {
    expect(userOf('alice', bodyOf<UserRecord>(userAlice))).toEqual({
      accessKey: 'alice',
      memberOf: ['devs', 'staff'],
      policy: ['readwrite', 'fx-photos'],
      status: 'enabled',
      hasPolicy: true,
    });
    expect(userOf('bob', bodyOf<UserRecord>(userBob))).toMatchObject({ memberOf: ['devs', 'ops'], policy: [], hasPolicy: false });
    expect(userOf('carol', bodyOf<UserRecord>(userCarol))).toMatchObject({ memberOf: [], status: 'disabled' });
  });

  it('takes a user without a status for an enabled one', () => {
    expect(userOf('x', {}).status).toBe('enabled');
  });
});

describe('groupOf', () => {
  it('shows members, policies and status (recorded answers)', () => {
    expect(groupOf('devs', bodyOf<GroupRecord>(groupDevs))).toEqual({ name: 'devs', members: ['alice', 'bob'], policy: 'readonly', status: 'enabled' });
    expect(groupOf('idle', bodyOf<GroupRecord>(groupIdle))).toEqual({ name: 'idle', members: [], policy: '', status: 'enabled' });
    expect(groupOf('x', {})).toEqual({ name: 'x', members: [], policy: '', status: 'enabled' });
  });
});

describe('policyOf', () => {
  it('writes a document as JSON text and keeps text as it is', () => {
    const document = bodyOf<unknown>(policyPhotos);
    expect(policyOf('fx-photos', document)).toEqual({ name: 'fx-photos', policy: JSON.stringify(document) });
    expect(policyOf('same', '{"a":1}')).toEqual({ name: 'same', policy: '{"a":1}' });
  });
});

describe('access keys', () => {
  const entries = bodyOf<{ accounts: ServiceAccountEntry[] }>(saListAlice).accounts;

  it('shows a row of the list', () => {
    expect(serviceAccountRowOf(entries[1])).toEqual({
      accessKey: 'fxkeyalice0001',
      name: 'backup',
      description: 'nightly backup',
      accountStatus: 'on',
      expiration: '2026-12-21T17:49:20Z',
    });
    expect(serviceAccountRowOf({}).expiration).toBeUndefined();
    expect(expirationOf(null)).toBeUndefined();
    expect(expirationOf('1970-01-01T00:00:00Z')).toBeUndefined();
    expect(expirationOf('2026-12-21T17:49:20Z')).toBe('2026-12-21T17:49:20Z');
  });

  it('shows the details of one key', () => {
    const details = serviceAccountOf(bodyOf<ServiceAccountRecord>(saInfo));
    expect(details).toMatchObject({ parentUser: 'alice', accountStatus: 'on', impliedPolicy: false, name: 'backup', description: 'nightly backup' });
    expect(JSON.parse(details.policy ?? '')).toMatchObject({ Version: '2012-10-17' });
  });

  it('shows no policy for a key that inherits an empty one (the key of the root user), and keeps text that is not JSON', () => {
    expect(serviceAccountOf({ impliedPolicy: true, policy: '{"Version":"","Statement":null}' }).policy).toBe('');
    expect(serviceAccountOf({ policy: '{"Statement":[]}' }).policy).toBe('');
    expect(serviceAccountOf({ policy: 'not json' }).policy).toBe('not json');
    expect(serviceAccountOf({}).policy).toBeUndefined();
  });

  it('shows the keys of a new access key', () => {
    expect(credentialsOf(bodyOf<{ credentials: { accessKey: string; secretKey: string } }>(saCreateCustom).credentials)).toEqual({
      accessKey: 'fxkeyalice0001',
      secretKey: 'fxsecretalice00001',
    });
  });
});

describe('documentOf', () => {
  it('reads policy text, treats blank as none and refuses what is not JSON', () => {
    expect(documentOf('{"a":1}')).toEqual({ a: 1 });
    expect(documentOf('  ')).toBeUndefined();
    expect(documentOf(undefined)).toBeUndefined();
    expect(() => documentOf('{oops')).toThrowError(ApiError);
  });
});

describe('serviceAccountCreationOf', () => {
  it('turns the form into what the server wants and leaves blanks out', () => {
    expect(
      serviceAccountCreationOf({ accessKey: 'k', secretKey: 's', name: 'n', comment: 'old comment', expiry: '2026-12-01T00:00:00Z', policy: '{"a":1}' }, 'alice'),
    ).toEqual({ targetUser: 'alice', accessKey: 'k', secretKey: 's', name: 'n', description: 'old comment', expiration: '2026-12-01T00:00:00Z', policy: { a: 1 } });
    expect(serviceAccountCreationOf({ accessKey: '', name: '', description: 'd' })).toEqual({
      targetUser: undefined,
      accessKey: undefined,
      secretKey: undefined,
      name: undefined,
      description: 'd',
      expiration: undefined,
      policy: undefined,
    });
  });
});

describe('serviceAccountChangeOf', () => {
  const explicit = bodyOf<ServiceAccountRecord>(saInfo);
  const inherited: ServiceAccountRecord = { impliedPolicy: true, policy: '{"Version":"2012-10-17","Statement":[]}' };

  it('sends what the form says, and no expiry means never', () => {
    const change = serviceAccountChangeOf({ policy: '{"Version":"2012-10-17"}', name: 'n', description: 'd', status: 'off', secretKey: 'new', expiry: '2027-01-01T00:00:00Z' }, explicit);
    expect(change).toEqual({
      newPolicy: { Version: '2012-10-17' },
      newSecretKey: 'new',
      newStatus: 'off',
      newName: 'n',
      newDescription: 'd',
      newExpiration: '2027-01-01T00:00:00Z',
    });
    expect(serviceAccountChangeOf({ policy: '' }, explicit)).toMatchObject({ newPolicy: undefined, newExpiration: NEVER_EXPIRES, newSecretKey: undefined, newStatus: undefined });
  });

  it('keeps a key that inherits the policy of its user inheriting when the policy comes back unchanged', () => {
    expect(serviceAccountChangeOf({ policy: JSON.stringify(JSON.parse(inherited.policy ?? ''), null, 4) }, inherited).newPolicy).toBeUndefined();
    expect(serviceAccountChangeOf({ policy: '{"Version":"2012-10-17","Statement":[1]}' }, inherited).newPolicy).toEqual({ Version: '2012-10-17', Statement: [1] });
    expect(serviceAccountChangeOf({}, inherited).newPolicy).toBeUndefined();
    expect(serviceAccountChangeOf({ policy: '{"a":1}' }, { impliedPolicy: true }).newPolicy).toEqual({ a: 1 });
    expect(() => serviceAccountChangeOf({ policy: '{oops' }, { impliedPolicy: true, policy: '{"a":1}' })).toThrowError(ApiError);
  });
});
