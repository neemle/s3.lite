// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import { ConsoleCall, Handler } from '../console-call';
import { CredentialStore } from '../signing/credential-store';
import { ServerClient } from '../server-client';
import { SignedHttp } from '../signing/signed-http';
import { bucketRoutes } from './bucket';

/**
 * The bucket administration handlers against a LIVE throw-away server (scripts/console_classic_dev.sh start with
 * S3LITE_DEV_KMS_KEY, and tunnel), including what an anonymous visitor gets after each change:
 *   S3LITE_LIVE_ENDPOINT=http://localhost:9000 S3LITE_LIVE_USER=admin S3LITE_LIVE_PASSWORD=... npm test
 * Without the endpoint the suite is skipped.
 */
const endpoint = process.env['S3LITE_LIVE_ENDPOINT'];

function handler(operation: string): Handler {
  return bucketRoutes.find((route) => route.operation === operation)!.handler;
}

function call(parts: Partial<ConsoleCall>): ConsoleCall {
  return { params: {}, query: {}, body: null, ...parts };
}

describe.skipIf(!endpoint)('bucket administration against a live server', () => {
  const bucket = `live-admin-${Date.now()}`;

  function signedIn(): ServerClient {
    TestBed.resetTestingModule();
    sessionStorage.clear();
    TestBed.inject(CredentialStore).signIn({ accessKey: process.env['S3LITE_LIVE_USER'] ?? 'admin', secretKey: process.env['S3LITE_LIVE_PASSWORD'] ?? '', endpoint: endpoint ?? '', region: 'us-east-1' });
    return TestBed.inject(ServerClient);
  }

  async function anonymous(method: string, path: string, body?: string): Promise<number> {
    return (await fetch(`${endpoint}/${bucket}${path}`, { method, body })).status;
  }

  it('moves the anonymous access of a bucket between private, public and per prefix rules', async () => {
    const client = signedIn();
    const http = TestBed.inject(SignedHttp);
    await handler('MakeBucket')(call({ body: { name: bucket } }), client);
    for (const key of ['top.txt', 'pub/a.txt', 'pub/deep/b.txt', 'other/c.txt']) {
      await http.send('PUT', `/${bucket}/${key}`, { body: key });
    }
    const info = async () => (await handler('BucketInfo')(call({ params: { name: bucket } }), client)) as { access: string };
    expect((await info()).access).toBe('PRIVATE');
    expect(await anonymous('GET', '/top.txt')).toBe(403);

    await handler('BucketSetPolicy')(call({ params: { name: bucket }, body: { access: 'PUBLIC' } }), client);
    expect((await info()).access).toBe('PUBLIC');
    expect(await anonymous('GET', '/top.txt')).toBe(200);
    expect(await anonymous('GET', '?list-type=2')).toBe(200);
    expect(await anonymous('PUT', '/up.txt', 'x')).toBe(403);

    await handler('BucketSetPolicy')(call({ params: { name: bucket }, body: { access: 'PRIVATE' } }), client);
    expect((await info()).access).toBe('PRIVATE');
    expect(await anonymous('GET', '/top.txt')).toBe(403);

    const rules = call({ params: { bucket } });
    await handler('SetAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'pub/', access: 'readonly' } }), client);
    await handler('SetAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'up/*', access: 'writeonly' } }), client);
    expect(await handler('ListAccessRulesWithBucket')(rules, client)).toEqual({
      accessRules: [
        { prefix: 'pub/', access: 'readonly' },
        { prefix: 'up/', access: 'writeonly' },
      ],
      total: 2,
    });
    expect((await info()).access).toBe('CUSTOM');
    expect(await anonymous('GET', '/pub/a.txt')).toBe(200);
    expect(await anonymous('GET', '/pub/deep/b.txt')).toBe(200);
    expect(await anonymous('GET', '/top.txt')).toBe(403);
    expect(await anonymous('GET', '?list-type=2&prefix=pub/')).toBe(200);
    expect(await anonymous('GET', '?list-type=2&prefix=pub/deep/')).toBe(200);
    expect(await anonymous('GET', '?list-type=2')).toBe(403);
    expect(await anonymous('PUT', '/up/x.txt', 'x')).toBe(200);
    expect(await anonymous('PUT', '/pub/x.txt', 'x')).toBe(403);
    expect(await anonymous('GET', '/up/x.txt')).toBe(403);

    await handler('SetAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: '/', access: 'readwrite' } }), client);
    expect(await anonymous('PUT', '/anywhere.txt', 'x')).toBe(200);
    expect(await anonymous('GET', '/anywhere.txt')).toBe(200);
    await handler('DeleteAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: '/' } }), client);
    expect(await anonymous('PUT', '/anywhere2.txt', 'x')).toBe(403);
    await handler('DeleteAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'pub/' } }), client);
    expect(await anonymous('GET', '/pub/a.txt')).toBe(403);
    await handler('DeleteAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'up/' } }), client);
    expect((await handler('ListAccessRulesWithBucket')(rules, client)) as unknown).toEqual({ accessRules: [], total: 0 });
    expect(await client.s3.bucketPolicy(bucket)).toBeNull();
  });

  it('keeps a hand written statement when a rule is added and removed', async () => {
    const client = signedIn();
    const denial = { Effect: 'Deny', Principal: { AWS: ['*'] }, Action: ['s3:DeleteObject'], Resource: [`arn:aws:s3:::${bucket}/keep/*`] };
    await client.s3.setBucketPolicy(bucket, JSON.stringify({ Version: '2012-10-17', Statement: [denial] }));
    expect(((await handler('BucketInfo')(call({ params: { name: bucket } }), client)) as { access: string }).access).toBe('CUSTOM');
    await handler('SetAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'pub/', access: 'readonly' } }), client);
    await handler('DeleteAccessRuleWithBucket')(call({ params: { bucket }, body: { prefix: 'pub/' } }), client);
    const left = JSON.parse((await client.s3.bucketPolicy(bucket)) as string) as { Statement: unknown[] };
    expect(left.Statement).toEqual([denial]);
    await handler('BucketSetPolicy')(call({ params: { name: bucket }, body: { access: 'PRIVATE' } }), client);
  });

  it('keeps the settings of a bucket: quota, versioning, tags, encryption and the default retention', async () => {
    const client = signedIn();
    const named = call({ params: { name: bucket, bucket_name: bucket } });
    await handler('SetBucketQuota')(call({ params: { name: bucket }, body: { enabled: true, amount: 5_242_880, quota_type: 'hard' } }), client);
    expect(await handler('GetBucketQuota')(named, client)).toEqual({ quota: 5_242_880, type: 'hard' });
    expect(((await handler('BucketInfo')(named, client)) as { details: { quota: unknown } }).details.quota).toEqual({ quota: 5_242_880, type: 'hard' });
    await handler('SetBucketQuota')(call({ params: { name: bucket }, body: { enabled: false } }), client);
    expect(await handler('GetBucketQuota')(named, client)).toEqual({});

    await handler('SetBucketVersioning')(call({ params: { bucket_name: bucket }, body: { enabled: true } }), client);
    expect(await handler('GetBucketVersioning')(named, client)).toEqual({ status: 'Enabled' });
    await handler('SetBucketVersioning')(call({ params: { bucket_name: bucket }, body: { enabled: false } }), client);
    expect(await handler('GetBucketVersioning')(named, client)).toEqual({ status: 'Suspended' });

    await handler('PutBucketTags')(call({ params: { bucket_name: bucket }, body: { tags: { env: 'prod', 'a key': 'a value' } } }), client);
    expect(((await handler('BucketInfo')(named, client)) as { details: { tags: unknown } }).details.tags).toEqual({ env: 'prod', 'a key': 'a value' });
    await handler('PutBucketTags')(call({ params: { bucket_name: bucket }, body: { tags: {} } }), client);
    expect(((await handler('BucketInfo')(named, client)) as { details: { tags?: unknown } }).details.tags ?? {}).toEqual({});

    await expect(handler('GetBucketEncryptionInfo')(named, client)).rejects.toMatchObject({ status: 404 });
    await handler('EnableBucketEncryption')(call({ params: { bucket_name: bucket }, body: { encType: 'sse-s3' } }), client);
    expect(await handler('GetBucketEncryptionInfo')(named, client)).toEqual({ algorithm: 'AES256', kmsMasterKeyID: undefined });
    await handler('EnableBucketEncryption')(call({ params: { bucket_name: bucket }, body: { encType: 'sse-kms', kmsKeyID: 'test-key' } }), client);
    expect(await handler('GetBucketEncryptionInfo')(named, client)).toEqual({ algorithm: 'aws:kms', kmsMasterKeyID: 'test-key' });
    await handler('DisableBucketEncryption')(named, client);
    await expect(handler('GetBucketEncryptionInfo')(named, client)).rejects.toMatchObject({ status: 404 });
  });

  it('sets the default retention of a bucket with object lock and removes the buckets again', async () => {
    const client = signedIn();
    const locked = `${bucket}-lock`;
    await handler('MakeBucket')(call({ body: { name: locked, locking: true } }), client);
    await handler('SetBucketRetentionConfig')(call({ params: { bucket_name: locked }, body: { mode: 'compliance', unit: 'years', validity: 2 } }), client);
    expect(await handler('GetBucketRetentionConfig')(call({ params: { bucket_name: locked } }), client)).toEqual({ mode: 'compliance', unit: 'years', validity: 2 });
    await handler('SetBucketRetentionConfig')(call({ params: { bucket_name: locked }, body: { mode: 'governance', unit: 'days', validity: 7 } }), client);
    expect(await handler('GetBucketRetentionConfig')(call({ params: { bucket_name: locked } }), client)).toEqual({ mode: 'governance', unit: 'days', validity: 7 });
    await handler('DeleteBucket')(call({ params: { name: locked } }), client);

    const http = TestBed.inject(SignedHttp);
    for (const key of ['top.txt', 'pub/a.txt', 'pub/deep/b.txt', 'other/c.txt', 'up.txt', 'up/x.txt', 'anywhere.txt']) {
      await http.send('DELETE', `/${bucket}/${key}`).catch(() => undefined);
    }
    await handler('DeleteBucket')(call({ params: { name: bucket } }), client).catch(() => undefined);
  });
});
