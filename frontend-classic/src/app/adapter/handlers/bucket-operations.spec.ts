// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { ConsoleCall, Handler } from '../console-call';
import accountAdmin from '../fixtures/account-admin.json';
import policyPublic from '../fixtures/bucket/policy-public.json';
import { S3Api } from '../signing/s3-api';
import { ApiError } from '../signing/signed-http';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketRoutes } from './bucket';

function handler(operation: string): Handler {
  return bucketRoutes.find((route) => route.operation === operation)!.handler;
}

function fakeS3() {
  const s3 = {
    createBucket: vi.fn().mockResolvedValue(undefined),
    deleteBucket: vi.fn().mockResolvedValue(undefined),
    setVersioning: vi.fn().mockResolvedValue(undefined),
    setObjectLock: vi.fn().mockResolvedValue(undefined),
    versioning: vi.fn(),
    objectLock: vi.fn(),
    bucketPolicy: vi.fn(),
  };
  const { client, admin } = fakeServerClient({}, [{ provide: S3Api, useValue: s3 }]);
  return { s3, client, admin };
}

function makeCall(body: unknown): ConsoleCall {
  return callOf({ body });
}

describe('MakeBucket', () => {
  it('makes a plain bucket and nothing else', async () => {
    const { s3, client, admin } = fakeS3();
    expect(await handler('MakeBucket')(makeCall({ name: 'plain' }), client)).toEqual({ bucketName: 'plain' });
    expect(s3.createBucket).toHaveBeenCalledExactlyOnceWith('plain', false);
    expect(s3.setVersioning).not.toHaveBeenCalled();
    expect(s3.setObjectLock).not.toHaveBeenCalled();
    expect(admin.setBucketQuota).not.toHaveBeenCalled();
  });

  it('turns versioning on, sets the quota and, with locking, the default retention', async () => {
    const { s3, client, admin } = fakeS3();
    await handler('MakeBucket')(makeCall({ name: 'ver', versioning: { enabled: true }, quota: { enabled: true, amount: 1048576, quota_type: 'hard' } }), client);
    expect(s3.setVersioning).toHaveBeenCalledExactlyOnceWith('ver', true);
    expect(admin.setBucketQuota).toHaveBeenCalledExactlyOnceWith('ver', 1048576);
    await handler('MakeBucket')(makeCall({ name: 'lock', locking: true, versioning: { enabled: true }, retention: { mode: 'compliance', unit: 'years', validity: 2 } }), client);
    await handler('MakeBucket')(makeCall({ name: 'lock2', locking: true, retention: { mode: 'governance', unit: 'days', validity: 1 } }), client);
    expect(s3.createBucket).toHaveBeenCalledWith('lock', true);
    // The lock implies versioning: no second call for it.
    expect(s3.setVersioning).toHaveBeenCalledTimes(1);
    expect(s3.setObjectLock.mock.calls).toEqual([
      ['lock', { mode: 'COMPLIANCE', unit: 'years', validity: 2 }],
      ['lock2', { mode: 'GOVERNANCE', unit: 'days', validity: 1 }],
    ]);
  });

  it('ignores a quota that is off or empty and a retention without locking', async () => {
    const { s3, client, admin } = fakeS3();
    await handler('MakeBucket')(makeCall({ name: 'b1', quota: { enabled: false, amount: 5 } }), client);
    await handler('MakeBucket')(makeCall({ name: 'b2', quota: { enabled: true } }), client);
    await handler('MakeBucket')(makeCall({ name: 'b3', retention: { mode: 'governance', unit: 'days', validity: 1 } }), client);
    expect(admin.setBucketQuota).not.toHaveBeenCalled();
    expect(s3.setObjectLock).not.toHaveBeenCalled();
  });

  it('takes a half made bucket back and tells what went wrong', async () => {
    const { s3, client, admin } = fakeS3();
    admin.setBucketQuota.mockRejectedValue(new ApiError(403, 'Access Denied.'));
    await expect(handler('MakeBucket')(makeCall({ name: 'half', quota: { enabled: true, amount: 5 } }), client)).rejects.toMatchObject({ status: 403 });
    expect(s3.deleteBucket).toHaveBeenCalledExactlyOnceWith('half');
  });

  it('still tells what went wrong when taking the bucket back fails too', async () => {
    const { s3, client, admin } = fakeS3();
    admin.setBucketQuota.mockRejectedValue(new ApiError(403, 'Access Denied.'));
    s3.deleteBucket.mockRejectedValue(new ApiError(500, 'again'));
    await expect(handler('MakeBucket')(makeCall({ name: 'half', quota: { enabled: true, amount: 5 } }), client)).rejects.toMatchObject({ status: 403 });
  });

  it('does not make the rest when the bucket itself cannot be made', async () => {
    const { s3, client, admin } = fakeS3();
    s3.createBucket.mockRejectedValue(new ApiError(409, 'exists', 'BucketAlreadyOwnedByYou'));
    await expect(handler('MakeBucket')(makeCall({ name: 'dup', quota: { enabled: true, amount: 5 } }), client)).rejects.toMatchObject({ status: 409 });
    expect(s3.deleteBucket).not.toHaveBeenCalled();
    expect(admin.setBucketQuota).not.toHaveBeenCalled();
  });
});

describe('DeleteBucket', () => {
  it('deletes the bucket', async () => {
    const { s3, client } = fakeS3();
    await handler('DeleteBucket')(callOf({ params: { name: 'gone' } }), client);
    expect(s3.deleteBucket).toHaveBeenCalledExactlyOnceWith('gone');
  });
});

describe('BucketInfo', () => {
  const infoCall = (name: string): ConsoleCall => callOf({ params: { name } });

  it('shows the bucket of the account with private access when it has no policy', async () => {
    const { s3, client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    s3.bucketPolicy.mockResolvedValue(null);
    expect(await handler('BucketInfo')(infoCall('alpha'), client)).toMatchObject({ name: 'alpha', access: 'PRIVATE', definition: undefined, rw_access: { read: true, write: true } });
  });

  it('shows the policy of a bucket that has one as its definition', async () => {
    const { s3, client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    const policy = JSON.stringify({ Statement: [{ Effect: 'Deny', Principal: '*', Action: 's3:DeleteObject', Resource: 'arn:aws:s3:::alpha/*' }] });
    s3.bucketPolicy.mockResolvedValue(policy);
    expect(await handler('BucketInfo')(infoCall('alpha'), client)).toMatchObject({ access: 'CUSTOM', definition: policy });
  });

  it('knows a bucket that anyone can read as public (recorded policy)', async () => {
    const { s3, client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    s3.bucketPolicy.mockResolvedValue(policyPublic.body.replaceAll('fx-admin', 'alpha'));
    expect(await handler('BucketInfo')(infoCall('alpha'), client)).toMatchObject({ access: 'PUBLIC' });
  });

  it('shows the bucket to a user who may not read its policy, and passes other failures on', async () => {
    const { s3, client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    s3.bucketPolicy.mockRejectedValueOnce(new ApiError(403, 'Access Denied.'));
    expect(await handler('BucketInfo')(infoCall('alpha'), client)).toMatchObject({ name: 'alpha', access: 'PRIVATE' });
    s3.bucketPolicy.mockRejectedValueOnce(new ApiError(500, 'boom'));
    await expect(handler('BucketInfo')(infoCall('alpha'), client)).rejects.toMatchObject({ status: 500 });
    s3.bucketPolicy.mockRejectedValueOnce(new Error('network'));
    await expect(handler('BucketInfo')(infoCall('alpha'), client)).rejects.toThrow('network');
  });

  it('answers 404 for a bucket the account does not have, and for an account without buckets', async () => {
    const { client, admin } = fakeS3();
    admin.account.mockResolvedValue(accountAdmin);
    await expect(handler('BucketInfo')(infoCall('nope'), client)).rejects.toMatchObject({ status: 404, code: 'NoSuchBucket' });
    admin.account.mockResolvedValue({ AccountName: 'x', Buckets: null });
    await expect(handler('BucketInfo')(infoCall('alpha'), client)).rejects.toMatchObject({ status: 404 });
  });
});

describe('versioning, object lock and share limit', () => {
  const named = (name: string): ConsoleCall => callOf({ params: { bucket_name: name } });

  it('tells the versioning status', async () => {
    const { s3, client } = fakeS3();
    s3.versioning.mockResolvedValue('Suspended');
    expect(await handler('GetBucketVersioning')(named('b'), client)).toEqual({ status: 'Suspended' });
  });

  it('tells whether object locking is enabled', async () => {
    const { s3, client } = fakeS3();
    s3.objectLock.mockResolvedValueOnce({ enabled: true }).mockResolvedValueOnce({ enabled: false });
    expect(await handler('GetBucketObjectLockingStatus')(named('b'), client)).toEqual({ object_locking_enabled: true });
    expect(await handler('GetBucketObjectLockingStatus')(named('b'), client)).toEqual({ object_locking_enabled: false });
  });

  it('tells the default retention in the words of the console, and answers 404 when there is none', async () => {
    const { s3, client } = fakeS3();
    s3.objectLock
      .mockResolvedValueOnce({ enabled: true, retention: { mode: 'COMPLIANCE', unit: 'years', validity: 2 } })
      .mockResolvedValueOnce({ enabled: true, retention: { mode: 'GOVERNANCE', unit: 'days', validity: 3 } })
      .mockResolvedValueOnce({ enabled: true });
    expect(await handler('GetBucketRetentionConfig')(named('b'), client)).toEqual({ mode: 'compliance', unit: 'years', validity: 2 });
    expect(await handler('GetBucketRetentionConfig')(named('b'), client)).toEqual({ mode: 'governance', unit: 'days', validity: 3 });
    await expect(handler('GetBucketRetentionConfig')(named('b'), client)).rejects.toMatchObject({ status: 404 });
  });

  it('says a share link lives at most seven days', async () => {
    const { client } = fakeS3();
    expect(await handler('GetMaxShareLinkExp')(callOf(), client)).toEqual({ exp: 604800 });
  });
});
