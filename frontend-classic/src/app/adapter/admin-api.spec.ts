// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminApi } from './admin-api';
import accountAdmin from './fixtures/account-admin.json';
import { SignedHttp } from './signing/signed-http';

describe('AdminApi', () => {
  const json = vi.fn();
  let api: AdminApi;

  beforeEach(() => {
    json.mockReset();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [{ provide: SignedHttp, useValue: { json } }] });
    api = TestBed.inject(AdminApi);
  });

  it('reads the account with a signed GET', async () => {
    json.mockResolvedValue(accountAdmin);
    const account = await api.account();
    expect(json).toHaveBeenCalledWith('GET', '/api/v1/account');
    expect(account.AccountName).toBe('admin');
    expect(account.Buckets?.map((bucket) => bucket.name)).toEqual(['alpha', 'beta-lock']);
  });

  it('sets the hard quota of a bucket in bytes (the body the live server answered to)', async () => {
    json.mockResolvedValue(undefined);
    await api.setBucketQuota('my bucket', 1048576);
    expect(json).toHaveBeenCalledWith('PUT', '/api/v1/buckets/my%20bucket/quota', { body: { quota: 1048576, size: 1048576, quotatype: 'hard' } });
  });

  it('reads the hard quota of a bucket, 0 when there is none', async () => {
    json.mockResolvedValueOnce({ quota: 5242880, size: 5242880, quotatype: 'hard' }).mockResolvedValueOnce({ size: 0 });
    expect(await api.bucketQuota('my bucket')).toBe(5242880);
    expect(json).toHaveBeenCalledWith('GET', '/api/v1/buckets/my%20bucket/quota');
    expect(await api.bucketQuota('plain')).toBe(0);
  });

  it('probes a path: the reply, or null when the server refuses or has nothing to say', async () => {
    json.mockResolvedValueOnce({ mode: 'online' });
    expect(await api.probe('/api/v1/info')).toEqual({ mode: 'online' });
    json.mockResolvedValueOnce(undefined);
    expect(await api.probe('/api/v1/info')).toBeNull();
    json.mockRejectedValueOnce(new Error('denied'));
    expect(await api.probe('/api/v1/info')).toBeNull();
  });
});
