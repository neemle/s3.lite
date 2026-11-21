// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { Handler } from '../console-call';
import accountAdmin from '../fixtures/account-admin.json';
import { S3Api } from '../signing/s3-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketSettingsRoutes } from './bucket-settings';

function handler(operation: string): Handler {
  return bucketSettingsRoutes.find((route) => route.operation === operation)!.handler;
}

function fakeS3() {
  const s3 = {
    setVersioning: vi.fn().mockResolvedValue(undefined),
    setObjectLock: vi.fn().mockResolvedValue(undefined),
    versioning: vi.fn(),
    objectLock: vi.fn(),
    encryption: vi.fn(),
    setEncryption: vi.fn().mockResolvedValue(undefined),
    deleteEncryption: vi.fn().mockResolvedValue(undefined),
    setTags: vi.fn().mockResolvedValue(undefined),
    bucketPolicy: vi.fn().mockResolvedValue(null),
  };
  const { client, admin } = fakeServerClient({}, [{ provide: S3Api, useValue: s3 }]);
  return { s3, client, admin };
}

const named = (body: unknown = null) => callOf({ params: { bucket_name: 'b' }, body });

describe('versioning', () => {
  it('tells the status and sets it on or off', async () => {
    const { s3, client } = fakeS3();
    s3.versioning.mockResolvedValue('Suspended');
    expect(await handler('GetBucketVersioning')(named(), client)).toEqual({ status: 'Suspended' });
    await handler('SetBucketVersioning')(named({ enabled: true }), client);
    await handler('SetBucketVersioning')(named({}), client);
    expect(s3.setVersioning.mock.calls).toEqual([
      ['b', true],
      ['b', false],
    ]);
  });
});

describe('object lock and the default retention', () => {
  it('tells whether object locking is enabled', async () => {
    const { s3, client } = fakeS3();
    s3.objectLock.mockResolvedValueOnce({ enabled: true }).mockResolvedValueOnce({ enabled: false });
    expect(await handler('GetBucketObjectLockingStatus')(named(), client)).toEqual({ object_locking_enabled: true });
    expect(await handler('GetBucketObjectLockingStatus')(named(), client)).toEqual({ object_locking_enabled: false });
  });

  it('tells the default retention in the words of the console, and answers 404 when there is none', async () => {
    const { s3, client } = fakeS3();
    s3.objectLock
      .mockResolvedValueOnce({ enabled: true, retention: { mode: 'COMPLIANCE', unit: 'years', validity: 2 } })
      .mockResolvedValueOnce({ enabled: true, retention: { mode: 'GOVERNANCE', unit: 'days', validity: 3 } })
      .mockResolvedValueOnce({ enabled: true });
    expect(await handler('GetBucketRetentionConfig')(named(), client)).toEqual({ mode: 'compliance', unit: 'years', validity: 2 });
    expect(await handler('GetBucketRetentionConfig')(named(), client)).toEqual({ mode: 'governance', unit: 'days', validity: 3 });
    await expect(handler('GetBucketRetentionConfig')(named(), client)).rejects.toMatchObject({ status: 404 });
  });

  it('sets the default retention', async () => {
    const { s3, client } = fakeS3();
    await handler('SetBucketRetentionConfig')(named({ mode: 'compliance', unit: 'years', validity: 2 }), client);
    await handler('SetBucketRetentionConfig')(named({ mode: 'governance', unit: 'days', validity: 7 }), client);
    expect(s3.setObjectLock.mock.calls).toEqual([
      ['b', { mode: 'COMPLIANCE', unit: 'years', validity: 2 }],
      ['b', { mode: 'GOVERNANCE', unit: 'days', validity: 7 }],
    ]);
  });
});

describe('quota', () => {
  const quotaCall = (body: unknown = null) => callOf({ params: { name: 'alpha' }, body });

  it('tells the hard quota in the shape of the console, and nothing when there is none', async () => {
    const { client, admin } = fakeS3();
    admin.bucketQuota.mockResolvedValueOnce(1048576).mockResolvedValueOnce(0);
    expect(await handler('GetBucketQuota')(quotaCall(), client)).toEqual({ quota: 1048576, type: 'hard' });
    expect(await handler('GetBucketQuota')(quotaCall(), client)).toEqual({});
    expect(admin.bucketQuota).toHaveBeenCalledWith('alpha');
  });

  it('sets the quota or removes it (off, or an amount missing) and answers with the bucket', async () => {
    const { client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    expect(await handler('SetBucketQuota')(quotaCall({ enabled: true, amount: 2048, quota_type: 'hard' }), client)).toMatchObject({ name: 'alpha' });
    await handler('SetBucketQuota')(quotaCall({ enabled: false, amount: 2048 }), client);
    await handler('SetBucketQuota')(quotaCall({ enabled: true }), client);
    expect(admin.setBucketQuota.mock.calls).toEqual([
      ['alpha', 2048],
      ['alpha', 0],
      ['alpha', 0],
    ]);
  });
});

describe('encryption', () => {
  it('tells the default encryption, with the key of a KMS one, and answers 404 when there is none', async () => {
    const { s3, client } = fakeS3();
    s3.encryption
      .mockResolvedValueOnce({ algorithm: 'AES256', keyId: '' })
      .mockResolvedValueOnce({ algorithm: 'aws:kms', keyId: 'test-key' })
      .mockResolvedValueOnce(null);
    expect(await handler('GetBucketEncryptionInfo')(named(), client)).toEqual({ algorithm: 'AES256', kmsMasterKeyID: undefined });
    expect(await handler('GetBucketEncryptionInfo')(named(), client)).toEqual({ algorithm: 'aws:kms', kmsMasterKeyID: 'test-key' });
    await expect(handler('GetBucketEncryptionInfo')(named(), client)).rejects.toMatchObject({ status: 404 });
  });

  it('turns encryption on with the keys of the server or with a named key, and off', async () => {
    const { s3, client } = fakeS3();
    await handler('EnableBucketEncryption')(named({ encType: 'sse-s3', kmsKeyID: 'ignored' }), client);
    await handler('EnableBucketEncryption')(named({ encType: 'sse-kms', kmsKeyID: 'k' }), client);
    await handler('EnableBucketEncryption')(named({ encType: 'sse-kms' }), client);
    await handler('DisableBucketEncryption')(named(), client);
    expect(s3.setEncryption.mock.calls).toEqual([
      ['b', { algorithm: 'AES256', keyId: '' }],
      ['b', { algorithm: 'aws:kms', keyId: 'k' }],
      ['b', { algorithm: 'aws:kms', keyId: '' }],
    ]);
    expect(s3.deleteEncryption).toHaveBeenCalledExactlyOnceWith('b');
  });
});

describe('tags', () => {
  it('replaces the tags of the bucket, and removes them with an empty or missing set', async () => {
    const { s3, client } = fakeS3();
    await handler('PutBucketTags')(named({ tags: { env: 'prod' } }), client);
    await handler('PutBucketTags')(named({}), client);
    expect(s3.setTags.mock.calls).toEqual([
      ['b', { env: 'prod' }],
      ['b', {}],
    ]);
  });
});
