// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import { ObjectDeleter } from '../objects/object-deleter';
import { ObjectLister } from '../objects/object-lister';
import { CredentialStore } from './credential-store';
import { S3Api } from './s3-api';
import { S3ObjectApi } from './s3-object-api';
import { SignedHttp } from './signed-http';

/**
 * Round trip of the XML builders and parsers against a LIVE throw-away server (scripts/console_classic_dev.sh start and tunnel):
 *   S3LITE_LIVE_ENDPOINT=http://localhost:9000 S3LITE_LIVE_USER=admin S3LITE_LIVE_PASSWORD=... npm test
 * Without the endpoint the suite is skipped: the unit tests of the same code run on recorded answers.
 */
const endpoint = process.env['S3LITE_LIVE_ENDPOINT'];

describe.skipIf(!endpoint)('S3 against a live server', () => {
  it('makes a bucket with object lock, and keeps tags, retention and legal hold of an object through the XML the console writes', async () => {
    TestBed.resetTestingModule();
    sessionStorage.clear();
    TestBed.inject(CredentialStore).signIn({ accessKey: process.env['S3LITE_LIVE_USER'] ?? 'admin', secretKey: process.env['S3LITE_LIVE_PASSWORD'] ?? '', endpoint: endpoint ?? '', region: 'us-east-1' });
    const s3 = TestBed.inject(S3Api);
    const objects = TestBed.inject(S3ObjectApi);
    const http = TestBed.inject(SignedHttp);
    const bucket = `live-${Date.now()}`;

    await s3.createBucket(bucket, true);
    await s3.setObjectLock(bucket, { mode: 'GOVERNANCE', unit: 'days', validity: 3 });
    expect(await s3.objectLock(bucket)).toEqual({ enabled: true, retention: { mode: 'GOVERNANCE', unit: 'days', validity: 3 } });
    expect(await s3.versioning(bucket)).toBe('Enabled');
    expect(await s3.bucketPolicy(bucket)).toBeNull();

    for (const name of ['a/1', 'a/2', 'b']) {
      await http.send('PUT', `/${bucket}/${name}`, { body: name });
    }
    const lister = TestBed.inject(ObjectLister);
    expect((await lister.all(bucket, { prefix: '', versions: false, folders: true })).folders).toEqual(['a/']);
    expect((await lister.all(bucket, { prefix: '', versions: true, folders: false })).objects.map((entry) => entry.key)).toEqual(['a/1', 'a/2', 'b']);
    const page = await s3.list(bucket, { prefix: '', versions: true, folders: false, limit: 2 });
    expect(page.objects).toHaveLength(2);
    expect((await s3.list(bucket, { prefix: '', versions: true, folders: false, limit: 2, cursor: page.next })).objects.map((entry) => entry.key)).toEqual(['b']);

    await objects.setTags(bucket, 'b', { team: 'blue', 'a key': 'a value' });
    expect(await objects.tags(bucket, 'b')).toEqual({ team: 'blue', 'a key': 'a value' });
    await objects.setRetention(bucket, 'b', { mode: 'GOVERNANCE', until: new Date(Date.now() + 86_400_000).toISOString() }, { bypass: true });
    expect((await objects.retention(bucket, 'b'))?.mode).toBe('GOVERNANCE');
    await objects.setLegalHold(bucket, 'b', true);
    expect(await objects.legalHold(bucket, 'b')).toBe('ON');
    const head = await objects.head(bucket, 'b');
    expect(head.headers['x-amz-tagging-count']).toBe('2');

    const deleter = TestBed.inject(ObjectDeleter);
    await expect(deleter.remove(bucket, [{ key: 'b', recursive: false }], { allVersions: true, nonCurrentOnly: false, bypass: false })).rejects.toMatchObject({ code: 'InvalidRequest' });
    await objects.setLegalHold(bucket, 'b', false);
    await objects.setRetention(bucket, 'b', undefined, { bypass: true });
    expect(await objects.retention(bucket, 'b')).toBeNull();

    const versions = await lister.all(bucket, { prefix: 'a/1', versions: true, folders: false });
    await objects.restore(bucket, 'a/1', versions.objects[0].versionId);
    await deleter.remove(bucket, [{ key: '', recursive: true }], { allVersions: true, nonCurrentOnly: false, bypass: true });
    expect((await lister.all(bucket, { prefix: '', versions: true, folders: false })).objects).toEqual([]);
    await s3.deleteBucket(bucket);
  });
});
