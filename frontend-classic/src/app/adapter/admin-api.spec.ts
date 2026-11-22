// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminApi } from './admin-api';
import accountAdmin from './fixtures/account-admin.json';
import targetsList from './fixtures/replication/targets-list.json';
import targetsNone from './fixtures/replication/targets-none.json';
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

  it('reads the state of the server', async () => {
    json.mockResolvedValue({ sqsARN: ['arn:a'] });
    expect(await api.info()).toEqual({ sqsARN: ['arn:a'] });
    expect(json).toHaveBeenCalledWith('GET', '/api/v1/info');
  });

  it('restarts the server', async () => {
    json.mockResolvedValue(undefined);
    await api.restart();
    expect(json).toHaveBeenCalledWith('POST', '/api/v1/service/restart');
  });

  it('lists the remote targets of a bucket (recorded answers), and takes null for none', async () => {
    json.mockResolvedValueOnce(JSON.parse(targetsList.body)).mockResolvedValueOnce(JSON.parse(targetsNone.body));
    expect((await api.replicationTargets('my bucket')).map((target) => target.targetbucket)).toEqual(['fx-dst', 'fx-loop-dst']);
    expect(json).toHaveBeenCalledWith('GET', '/api/v1/buckets/my%20bucket/replication-targets');
    expect(await api.replicationTargets('plain')).toEqual([]);
  });

  it('makes a remote target and answers its ARN, and removes it by ARN', async () => {
    json.mockResolvedValueOnce({ arn: 'arn:x' }).mockResolvedValueOnce(undefined);
    const target = { endpoint: 'h:9000', targetbucket: 't', secure: false, type: 'replication' as const };
    expect(await api.setReplicationTarget('src', target)).toBe('arn:x');
    expect(json).toHaveBeenCalledWith('PUT', '/api/v1/buckets/src/replication-targets', { body: target });
    await api.removeReplicationTarget('src', 'arn:x');
    expect(json).toHaveBeenLastCalledWith('DELETE', '/api/v1/buckets/src/replication-targets', { query: { arn: 'arn:x' } });
  });
});
