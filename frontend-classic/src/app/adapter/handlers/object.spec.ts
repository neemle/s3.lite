// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { ConsoleCall, Handler } from '../console-call';
import { ObjectDeleter } from '../objects/object-deleter';
import { ObjectDetailsReader } from '../objects/object-details-reader';
import { ObjectLister } from '../objects/object-lister';
import { ZipDownloader } from '../objects/zip-downloader';
import { S3ObjectApi } from '../signing/s3-object-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { listed } from '../testing/listed-object';
import { objectRoutes } from './object';

function handler(operation: string): Handler {
  return objectRoutes.find((route) => route.operation === operation)!.handler;
}

function objectCall(query: Record<string, string>, body: unknown = null): ConsoleCall {
  return callOf({ params: { bucket_name: 'bkt' }, query: Object.fromEntries(Object.entries(query).map(([name, value]) => [name, [value]])), body });
}

function fakes(objects: Record<string, unknown> = {}) {
  const lister = { all: vi.fn() };
  const deleter = { remove: vi.fn().mockResolvedValue(undefined) };
  const details = { read: vi.fn() };
  const zip = { zip: vi.fn() };
  const { client } = fakeServerClient({}, [
    { provide: S3ObjectApi, useValue: objects },
    { provide: ObjectLister, useValue: lister },
    { provide: ObjectDeleter, useValue: deleter },
    { provide: ObjectDetailsReader, useValue: details },
    { provide: ZipDownloader, useValue: zip },
  ]);
  return { client, lister, deleter, details, zip };
}

describe('ListObjects', () => {
  it('lists the folders of a prefix as rows, then the objects, as the console shows them', async () => {
    const { client, lister, details } = fakes();
    lister.all.mockResolvedValue({ folders: ['docs/'], objects: [listed('top.txt', { versionId: 'v1', size: 3, etag: 'abc' })] });
    const reply = await handler('ListObjects')(objectCall({ prefix: 'p/' }), client);
    expect(lister.all).toHaveBeenCalledExactlyOnceWith('bkt', { prefix: 'p/', versions: false, folders: true });
    expect(details.read).not.toHaveBeenCalled();
    expect(reply).toEqual({
      objects: [
        { name: 'docs/', size: 0 },
        { name: 'top.txt', size: 3, last_modified: '2026-01-01T00:00:00Z', etag: 'abc', version_id: 'v1', is_latest: true, is_delete_marker: false },
      ],
      total: 2,
    });
  });

  it('lists versions and every key below the prefix when asked, with the details of each version', async () => {
    const { client, lister, details } = fakes();
    lister.all.mockResolvedValue({ folders: [], objects: [listed('a', { deleteMarker: true }), listed('a', { versionId: '' })] });
    details.read.mockResolvedValue([null, { tags: { team: 'blue' }, retention: { mode: 'COMPLIANCE', until: '2027-01-01T00:00:00.000Z' }, legalHold: 'ON' }]);
    const reply = (await handler('ListObjects')(objectCall({ prefix: 'a', with_versions: 'true', recursive: 'true', with_metadata: 'true' }), client)) as { objects: Record<string, unknown>[] };
    expect(lister.all).toHaveBeenCalledExactlyOnceWith('bkt', { prefix: 'a', versions: true, folders: false });
    expect(reply.objects[0]).toMatchObject({ is_delete_marker: true });
    expect(reply.objects[0]['tags']).toBeUndefined();
    expect(reply.objects[1]).toMatchObject({ version_id: undefined, tags: { team: 'blue' }, user_tags: { team: 'blue' }, retention_mode: 'COMPLIANCE', retention_until_date: '2027-01-01T00:00:00.000Z', legal_hold_status: 'ON' });
  });

  it('shows a version without lock details when the bucket has no object lock', async () => {
    const { client, lister, details } = fakes();
    lister.all.mockResolvedValue({ folders: [], objects: [listed('a')] });
    details.read.mockResolvedValue([{ tags: {}, retention: null, legalHold: null }]);
    const reply = (await handler('ListObjects')(objectCall({ with_metadata: 'true' }), client)) as { objects: Record<string, unknown>[] };
    expect(reply.objects[0]).toMatchObject({ tags: {}, retention_mode: undefined, retention_until_date: undefined, legal_hold_status: undefined });
  });
});

describe('DeleteObject and DeleteMultipleObjects', () => {
  it('deletes an object, a version or a folder with the options of the query', async () => {
    const { client, deleter } = fakes();
    await handler('DeleteObject')(objectCall({ prefix: 'dir/', recursive: 'true', all_versions: 'true', bypass: 'true' }), client);
    await handler('DeleteObject')(objectCall({ prefix: 'a', version_id: 'v1', non_current_versions: 'true' }), client);
    expect(deleter.remove.mock.calls).toEqual([
      ['bkt', [{ key: 'dir/', versionId: undefined, recursive: true }], { allVersions: true, nonCurrentOnly: false, bypass: true }],
      ['bkt', [{ key: 'a', versionId: 'v1', recursive: false }], { allVersions: false, nonCurrentOnly: true, bypass: false }],
    ]);
  });

  it('deletes the files of a selection, whatever the console left out of them', async () => {
    const { client, deleter } = fakes();
    await handler('DeleteMultipleObjects')(objectCall({ all_versions: 'true' }, [{ path: 'a', versionID: 'v1' }, { path: 'dir/', recursive: true, versionID: '' }, {}]), client);
    expect(deleter.remove).toHaveBeenCalledExactlyOnceWith(
      'bkt',
      [
        { key: 'a', versionId: 'v1', recursive: false },
        { key: 'dir/', versionId: undefined, recursive: true },
        { key: '', versionId: undefined, recursive: false },
      ],
      { allVersions: true, nonCurrentOnly: false, bypass: false },
    );
  });

  it('deletes nothing for an empty selection', async () => {
    const { client, deleter } = fakes();
    await handler('DeleteMultipleObjects')(objectCall({}), client);
    expect(deleter.remove).toHaveBeenCalledExactlyOnceWith('bkt', [], { allVersions: false, nonCurrentOnly: false, bypass: false });
  });
});

describe('downloads', () => {
  it('gives the bytes of an object as a blob', async () => {
    const read = vi.fn().mockResolvedValue(new Response('bytes'));
    const { client } = fakes({ read });
    const blob = (await handler('Download Object')(objectCall({ prefix: 'a', version_id: 'v1' }), client)) as Blob;
    expect(await blob.text()).toBe('bytes');
    expect(read).toHaveBeenCalledExactlyOnceWith('bkt', 'a', 'v1');
  });

  it('packs a selection into one archive', async () => {
    const { client, zip } = fakes();
    zip.zip.mockResolvedValue(new Blob(['zip']));
    await handler('DownloadMultipleObjects')(objectCall({}, ['a', 'dir/']), client);
    await handler('DownloadMultipleObjects')(objectCall({}), client);
    expect(zip.zip.mock.calls).toEqual([
      ['bkt', ['a', 'dir/']],
      ['bkt', []],
    ]);
  });
});

describe('ShareObject', () => {
  it('signs a link for the time asked, for a version when there is one', async () => {
    const link = vi.fn().mockResolvedValue('http://signed');
    const { client } = fakes({ link });
    expect(await handler('ShareObject')(objectCall({ prefix: 'a', version_id: 'v1', expires: '3600s' }), client)).toBe('http://signed');
    await handler('ShareObject')(objectCall({ prefix: 'a', version_id: 'null' }), client);
    expect(link.mock.calls).toEqual([
      ['bkt', 'a', { seconds: 3600, versionId: 'v1' }],
      ['bkt', 'a', { seconds: 86400, versionId: undefined }],
    ]);
  });

  it('refuses a time above seven days', async () => {
    const { client } = fakes({ link: vi.fn() });
    await expect(handler('ShareObject')(objectCall({ prefix: 'a', expires: '8760h' }), client)).rejects.toMatchObject({ status: 400 });
  });
});

describe('lock and tag operations', () => {
  it('sets the legal hold on or off', async () => {
    const setLegalHold = vi.fn().mockResolvedValue(undefined);
    const { client } = fakes({ setLegalHold });
    await handler('PutObjectLegalHold')(objectCall({ prefix: 'a', version_id: 'v1' }, { status: 'enabled' }), client);
    await handler('PutObjectLegalHold')(objectCall({ prefix: 'a' }, { status: 'disabled' }), client);
    expect(setLegalHold.mock.calls).toEqual([
      ['bkt', 'a', true, 'v1'],
      ['bkt', 'a', false, undefined],
    ]);
  });

  it('sets a retention from the date the console sends, with the bypass when asked', async () => {
    const setRetention = vi.fn().mockResolvedValue(undefined);
    const { client } = fakes({ setRetention });
    await handler('PutObjectRetention')(objectCall({ prefix: 'a', version_id: 'v1' }, { mode: 'compliance', expires: '2027-03-04T23:59:59Z' }), client);
    await handler('PutObjectRetention')(objectCall({ prefix: 'a' }, { mode: 'governance', expires: '2027-03-04T23:59:59Z', governance_bypass: true }), client);
    expect(setRetention.mock.calls).toEqual([
      ['bkt', 'a', { mode: 'COMPLIANCE', until: '2027-03-04T23:59:59.000Z' }, { versionId: 'v1', bypass: false }],
      ['bkt', 'a', { mode: 'GOVERNANCE', until: '2027-03-04T23:59:59.000Z' }, { versionId: undefined, bypass: true }],
    ]);
  });

  it('refuses a retention date that is not a date', async () => {
    const { client } = fakes({ setRetention: vi.fn() });
    await expect(handler('PutObjectRetention')(objectCall({ prefix: 'a' }, { mode: 'governance', expires: 'someday' }), client)).rejects.toMatchObject({ status: 400, message: 'someday is not a date' });
  });

  it('removes a retention with the governance bypass', async () => {
    const setRetention = vi.fn().mockResolvedValue(undefined);
    const { client } = fakes({ setRetention });
    await handler('DeleteObjectRetention')(objectCall({ prefix: 'a', version_id: 'v1' }), client);
    expect(setRetention).toHaveBeenCalledExactlyOnceWith('bkt', 'a', undefined, { versionId: 'v1', bypass: true });
  });

  it('replaces the tags, or removes them when the console sends none', async () => {
    const setTags = vi.fn().mockResolvedValue(undefined);
    const { client } = fakes({ setTags });
    await handler('PutObjectTags')(objectCall({ prefix: 'a', version_id: 'v1' }, { tags: { team: 'blue' } }), client);
    await handler('PutObjectTags')(objectCall({ prefix: 'a' }, {}), client);
    expect(setTags.mock.calls).toEqual([
      ['bkt', 'a', { team: 'blue' }, 'v1'],
      ['bkt', 'a', {}, undefined],
    ]);
  });

  it('restores a version by copying it, and refuses to restore an object that has no version', async () => {
    const restore = vi.fn().mockResolvedValue(undefined);
    const { client } = fakes({ restore });
    await handler('PutObjectRestore')(objectCall({ prefix: 'a', version_id: 'v1' }), client);
    expect(restore).toHaveBeenCalledExactlyOnceWith('bkt', 'a', 'v1');
    await expect(handler('PutObjectRestore')(objectCall({ prefix: 'a', version_id: '' }), client)).rejects.toMatchObject({ status: 400 });
  });
});

describe('GetObjectMetadata', () => {
  it('shows the headers and the custom metadata the way the console named them, and the tags', async () => {
    const head = vi.fn().mockResolvedValue({ headers: { 'content-type': 'text/plain', 'x-amz-tagging-count': '2' }, metadata: { color: 'red' } });
    const tags = vi.fn().mockResolvedValue({ team: 'blue', env: 'a b' });
    const { client } = fakes({ head, tags });
    expect(await handler('GetObjectMetadata')(objectCall({ prefix: 'a', versionID: 'v1' }), client)).toEqual({
      objectMetadata: { 'Content-Type': 'text/plain', 'X-Amz-Meta-Color': 'red', 'X-Amz-Tagging': 'team=blue&env=a+b' },
    });
    expect(head).toHaveBeenCalledExactlyOnceWith('bkt', 'a', 'v1');
    expect(tags).toHaveBeenCalledExactlyOnceWith('bkt', 'a', 'v1');
  });

  it('reads no tags for an object that has none', async () => {
    const tags = vi.fn();
    const { client } = fakes({ head: vi.fn().mockResolvedValue({ headers: { 'x-amz-tagging-count': '0' }, metadata: {} }), tags });
    expect(await handler('GetObjectMetadata')(objectCall({ prefix: 'a' }), client)).toEqual({ objectMetadata: {} });
    expect(tags).not.toHaveBeenCalled();
  });
});

describe('upload', () => {
  it('is not an operation of the route table: the console uploads with signed requests of its own', async () => {
    const { client } = fakes();
    await expect(handler('BucketsBucketNameObjectsUploadPost')(objectCall({}), client)).rejects.toMatchObject({ status: 501 });
  });
});
