// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import encryptionAes256 from '../fixtures/bucket/encryption-aes256.json';
import encryptionKms from '../fixtures/bucket/encryption-kms.json';
import encryptionNone from '../fixtures/bucket/encryption-none.json';
import bucketExists from '../fixtures/s3/bucket-exists.json';
import bucketNotEmpty from '../fixtures/s3/bucket-not-empty.json';
import policy from '../fixtures/s3/bucket-policy.json';
import policyNone from '../fixtures/s3/bucket-policy-none.json';
import objectLockEnabled from '../fixtures/s3/object-lock-enabled.json';
import objectLockMissing from '../fixtures/s3/object-lock-missing.json';
import objectLockWithRule from '../fixtures/s3/object-lock-with-rule.json';
import page1 from '../fixtures/s3/list-objects-page-1.json';
import versionsPage1 from '../fixtures/s3/list-versions-page-1.json';
import versioningEnabled from '../fixtures/s3/versioning-enabled.json';
import notificationOne from '../fixtures/events/notification-one.json';
import replicationAfterDelete from '../fixtures/replication/replication-after-delete.json';
import replicationNoRole from '../fixtures/replication/replication-put-no-role.json';
import replicationOne from '../fixtures/replication/replication-one.json';
import { FetchStub, signInForTest } from '../testing/stub-fetch';
import { S3Api } from './s3-api';

describe('S3Api', () => {
  let api: S3Api;

  beforeEach(() => {
    signInForTest();
    api = TestBed.inject(S3Api);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('creates a bucket, with the object lock header when asked', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 200, body: '' }]);
    await api.createBucket('plain', false);
    await api.createBucket('locked', true);
    expect(stub.calls.map((call) => [call.method, call.target])).toEqual([
      ['PUT', '/plain'],
      ['PUT', '/locked'],
    ]);
    expect(stub.calls[0].headers['x-amz-bucket-object-lock-enabled']).toBeUndefined();
    expect(stub.calls[1].headers['x-amz-bucket-object-lock-enabled']).toBe('true');
  });

  it('says why a bucket cannot be made or deleted (recorded answers)', async () => {
    new FetchStub([bucketExists, bucketNotEmpty]);
    await expect(api.createBucket('fx-lock', false)).rejects.toMatchObject({ status: 409 });
    await expect(api.deleteBucket('fx-lock')).rejects.toMatchObject({ status: 409, code: 'BucketNotEmpty', message: expect.stringContaining('not empty') });
  });

  it('deletes a bucket', async () => {
    const stub = new FetchStub([{ status: 204, body: '' }]);
    await api.deleteBucket('old');
    expect(stub.calls[0]).toMatchObject({ method: 'DELETE', target: '/old' });
  });

  it('lists a page of objects with a delimiter and gives the cursor of the next one', async () => {
    const stub = new FetchStub([page1]);
    const page = await api.list('fx-ver', { prefix: 'docs/', versions: false, folders: true, limit: 1 });
    expect(stub.calls[0].target).toBe('/fx-ver?delimiter=%2F&list-type=2&max-keys=1&prefix=docs%2F');
    expect(page.next?.['continuation-token']).toBeTruthy();
  });

  it('lists every key below a prefix without a delimiter, and sends the cursor back', async () => {
    const stub = new FetchStub([page1]);
    await api.list('fx-ver', { prefix: '', versions: false, folders: false, limit: 5, cursor: { 'continuation-token': 'a+b=' } });
    expect(stub.calls[0].target).toBe('/fx-ver?continuation-token=a%2Bb%3D&list-type=2&max-keys=5');
  });

  it('lists versions and sends the markers of the previous page', async () => {
    const stub = new FetchStub([versionsPage1]);
    const page = await api.list('fx-ver', { prefix: 'docs/', versions: true, folders: false, limit: 2, cursor: { 'key-marker': 'k', 'version-id-marker': 'v' } });
    expect(stub.calls[0].target).toBe('/fx-ver?key-marker=k&max-keys=2&prefix=docs%2F&version-id-marker=v&versions=');
    expect(page.objects).toHaveLength(2);
  });

  it('reads and sets the versioning', async () => {
    const stub = new FetchStub([versioningEnabled, { status: 200, body: '' }]);
    expect(await api.versioning('fx-ver')).toBe('Enabled');
    await api.setVersioning('fx-ver', false);
    expect(stub.calls[1]).toMatchObject({ method: 'PUT', target: '/fx-ver?versioning=', body: expect.stringContaining('<Status>Suspended</Status>') });
    expect(stub.calls[1].headers['x-amz-checksum-sha256']).toBeTruthy();
  });

  it('reads the object lock of a bucket: with a rule, without one, and not at all', async () => {
    new FetchStub([objectLockWithRule, objectLockEnabled, objectLockMissing]);
    expect(await api.objectLock('b')).toEqual({ enabled: true, retention: { mode: 'COMPLIANCE', unit: 'years', validity: 2 } });
    expect(await api.objectLock('b')).toEqual({ enabled: true });
    expect(await api.objectLock('b')).toEqual({ enabled: false });
  });

  it('does not hide other failures of the object lock call', async () => {
    new FetchStub([{ status: 403, body: '<Error><Code>AccessDenied</Code><Message>Access Denied.</Message></Error>' }]);
    await expect(api.objectLock('b')).rejects.toMatchObject({ status: 403, code: 'AccessDenied' });
  });

  it('sets the object lock with and without a default retention', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 200, body: '' }]);
    await api.setObjectLock('b');
    await api.setObjectLock('b', { mode: 'GOVERNANCE', unit: 'days', validity: 3 });
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b?object-lock=' });
    expect(stub.calls[1].body).toContain('<Days>3</Days>');
  });

  it('reads the policy of a bucket, none when it has none, and fails on other errors', async () => {
    new FetchStub([policy, policyNone, { status: 403, body: '<Error><Code>AccessDenied</Code><Message>no</Message></Error>' }]);
    expect(JSON.parse((await api.bucketPolicy('b')) as string)).toMatchObject({ Version: '2012-10-17' });
    expect(await api.bucketPolicy('b')).toBeNull();
    await expect(api.bucketPolicy('b')).rejects.toMatchObject({ status: 403 });
  });

  it('replaces the policy of a bucket and removes it', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 204, body: '' }]);
    await api.setBucketPolicy('b', '{"Version":"2012-10-17"}');
    await api.deleteBucketPolicy('b');
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b?policy=', body: '{"Version":"2012-10-17"}' });
    expect(stub.calls[0].headers['content-type']).toBe('application/json');
    expect(stub.calls[1]).toMatchObject({ method: 'DELETE', target: '/b?policy=' });
  });

  it('reads the default encryption of a bucket (recorded answers), none when it has none, and fails on other errors', async () => {
    new FetchStub([encryptionAes256, encryptionKms, encryptionNone, { status: 403, body: '<Error><Code>AccessDenied</Code><Message>no</Message></Error>' }]);
    expect(await api.encryption('b')).toEqual({ algorithm: 'AES256', keyId: '' });
    expect(await api.encryption('b')).toEqual({ algorithm: 'aws:kms', keyId: 'test-key' });
    expect(await api.encryption('b')).toBeNull();
    await expect(api.encryption('b')).rejects.toMatchObject({ status: 403 });
  });

  it('sets and removes the default encryption', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 204, body: '' }]);
    await api.setEncryption('b', { algorithm: 'aws:kms', keyId: 'k' });
    await api.deleteEncryption('b');
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b?encryption=' });
    expect(stub.calls[0].body).toContain('<KMSMasterKeyID>k</KMSMasterKeyID>');
    expect(stub.calls[0].headers['x-amz-checksum-sha256']).toBeTruthy();
    expect(stub.calls[1]).toMatchObject({ method: 'DELETE', target: '/b?encryption=' });
  });

  it('replaces the tags of a bucket, and removes them when the set is empty', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 204, body: '' }]);
    await api.setTags('b', { env: 'prod' });
    await api.setTags('b', {});
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b?tagging=' });
    expect(stub.calls[0].body).toContain('<Key>env</Key><Value>prod</Value>');
    expect(stub.calls[1]).toMatchObject({ method: 'DELETE', target: '/b?tagging=' });
  });

  it('reads and replaces the event subscriptions of a bucket (recorded document)', async () => {
    const stub = new FetchStub([notificationOne, { status: 200, body: '' }]);
    const subscriptions = await api.subscriptions('b');
    expect(subscriptions).toHaveLength(1);
    await api.setSubscriptions('b', subscriptions);
    expect(stub.calls[0]).toMatchObject({ method: 'GET', target: '/b?notification=' });
    expect(stub.calls[1]).toMatchObject({ method: 'PUT', target: '/b?notification=' });
    expect(stub.calls[1].body).toContain('<Queue>arn:minio:sqs::1:webhook</Queue>');
  });

  it('reads the replication document of a bucket, and takes the answer "not found" as no rules (recorded answers)', async () => {
    new FetchStub([replicationOne, replicationAfterDelete]);
    expect((await api.replication('b')).rules.map((rule) => rule.id)).toEqual(['all']);
    expect(await api.replication('b')).toEqual({ role: '', rules: [] });
  });

  it('passes on any other failure of the replication read', async () => {
    new FetchStub([{ status: 500, body: '<Error><Code>InternalError</Code><Message>boom</Message></Error>' }]);
    await expect(api.replication('b')).rejects.toMatchObject({ status: 500 });
  });

  it('writes the replication document with the role the server insists on, and removes it (recorded refusal)', async () => {
    const stub = new FetchStub([{ status: 200, body: '' }, { status: 204, body: '' }, replicationNoRole]);
    await api.setReplication('b', { role: '', rules: [] });
    await api.deleteReplication('b');
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b?replication=' });
    expect(stub.calls[0].body).toContain('<Role></Role>');
    expect(stub.calls[1]).toMatchObject({ method: 'DELETE', target: '/b?replication=' });
    await expect(api.setReplication('b', { role: '', rules: [] })).rejects.toMatchObject({ status: 400, code: 'MalformedXML' });
  });
});
