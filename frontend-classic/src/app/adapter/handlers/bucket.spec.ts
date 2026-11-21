// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import accountAdmin from '../fixtures/account-admin.json';
import accountCustom from '../fixtures/account-custom.json';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketRoutes } from './bucket';
import { bucketOf } from './bucket-info';

const listBuckets = bucketRoutes.find((route) => route.operation === 'ListBuckets')!.handler;

describe('ListBuckets', () => {
  it('lists the buckets of the account with usage, versioning, locking and access (recorded account)', async () => {
    const { client, admin } = fakeServerClient();
    admin.account.mockResolvedValue(accountAdmin);
    const reply = (await listBuckets(callOf(), client)) as { buckets: Record<string, unknown>[]; total: number };
    expect(reply.total).toBe(2);
    expect(reply.buckets[0]).toEqual({
      name: 'alpha',
      size: 0,
      objects: 0,
      creation_date: '2026-11-21T12:44:00.346789976Z',
      rw_access: { read: true, write: true },
      details: { versioning: false, versioningSuspended: false, locking: false, replication: false, tags: undefined, quota: undefined },
    });
    expect(reply.buckets[1]).toMatchObject({ name: 'beta-lock', details: { versioning: true, locking: true } });
  });

  it('shows the read only access of a user and an empty list for an account without buckets', async () => {
    const { client, admin } = fakeServerClient();
    admin.account.mockResolvedValue(accountCustom);
    expect(await listBuckets(callOf(), client)).toMatchObject({ buckets: [{ name: 'alpha', rw_access: { read: true, write: false } }] });
    admin.account.mockResolvedValue({ AccountName: 'x', Buckets: null });
    expect(await listBuckets(callOf(), client)).toEqual({ buckets: [], total: 0 });
  });
});

describe('bucketOf', () => {
  it('shows a quota that is set as a hard quota and leaves out one that is not', () => {
    expect(bucketOf({ name: 'q', details: { quota: { quota: 1048576 } } }).details?.quota).toEqual({ quota: 1048576, type: 'hard' });
    expect(bucketOf({ name: 'q', details: { quota: { quota: 0 } } }).details?.quota).toBeUndefined();
  });

  it('defaults what the server leaves out', () => {
    expect(bucketOf({ name: 'bare' })).toEqual({
      name: 'bare',
      size: 0,
      objects: 0,
      creation_date: undefined,
      rw_access: { read: false, write: false },
      details: undefined,
    });
    expect(bucketOf({ name: 'part', access: {} }).rw_access).toEqual({ read: false, write: false });
  });
});
