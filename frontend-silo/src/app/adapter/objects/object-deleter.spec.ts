// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DeleteFailure } from '../s3-xml/delete-objects-xml';
import { S3ObjectApi } from '../signing/s3-object-api';
import { listed } from '../testing/listed-object';
import { ObjectDeleter } from './object-deleter';
import { ObjectLister } from './object-lister';

const PLAIN = { allVersions: false, nonCurrentOnly: false, bypass: false };

describe('ObjectDeleter', () => {
  const removeMany = vi.fn<(bucket: string, targets: unknown[], bypass: boolean) => Promise<DeleteFailure[]>>();
  const all = vi.fn();
  let deleter: ObjectDeleter;

  beforeEach(() => {
    removeMany.mockReset().mockResolvedValue([]);
    all.mockReset();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: S3ObjectApi, useValue: { removeMany } },
        { provide: ObjectLister, useValue: { all } },
      ],
    });
    deleter = TestBed.inject(ObjectDeleter);
  });

  it('deletes one object by its key, with the bypass when asked', async () => {
    await deleter.remove('b', [{ key: 'a.txt', recursive: false }], { ...PLAIN, bypass: true });
    expect(removeMany).toHaveBeenCalledExactlyOnceWith('b', [{ key: 'a.txt' }], true);
    expect(all).not.toHaveBeenCalled();
  });

  it('deletes one version for good', async () => {
    await deleter.remove('b', [{ key: 'a.txt', versionId: 'v1', recursive: false }], PLAIN);
    expect(removeMany).toHaveBeenCalledExactlyOnceWith('b', [{ key: 'a.txt', versionId: 'v1' }], false);
  });

  it('deletes a folder with everything below it, folder marker included', async () => {
    all.mockResolvedValue({ folders: [], objects: [listed('dir/'), listed('dir/a'), listed('dir/sub/b')] });
    await deleter.remove('b', [{ key: 'dir/', recursive: true }], PLAIN);
    expect(all).toHaveBeenCalledExactlyOnceWith('b', { prefix: 'dir/', versions: false, folders: false });
    expect(removeMany.mock.calls[0][1]).toEqual([{ key: 'dir/' }, { key: 'dir/a' }, { key: 'dir/sub/b' }]);
  });

  it('deletes every version of an object and nothing of the keys that only start with its name', async () => {
    all.mockResolvedValue({ folders: [], objects: [listed('a.txt', { versionId: 'v2' }), listed('a.txt', { versionId: 'v1', latest: false }), listed('a.txt.bak', { versionId: 'v9' })] });
    await deleter.remove('b', [{ key: 'a.txt', recursive: false }], { ...PLAIN, allVersions: true });
    expect(all).toHaveBeenCalledExactlyOnceWith('b', { prefix: 'a.txt', versions: true, folders: false });
    expect(removeMany.mock.calls[0][1]).toEqual([
      { key: 'a.txt', versionId: 'v2' },
      { key: 'a.txt', versionId: 'v1' },
    ]);
  });

  it('can keep the current version and delete only the older ones of a folder', async () => {
    all.mockResolvedValue({ folders: [], objects: [listed('d/a', { versionId: 'v2' }), listed('d/a', { versionId: 'v1', latest: false })] });
    await deleter.remove('b', [{ key: 'd/', recursive: true }], { ...PLAIN, nonCurrentOnly: true });
    expect(removeMany.mock.calls[0][1]).toEqual([{ key: 'd/a', versionId: 'v1' }]);
  });

  it('deletes several things at once and sends at most a thousand per call', async () => {
    all.mockResolvedValue({ folders: [], objects: Array.from({ length: 2500 }, (_unused, index) => listed(`d/${index}`)) });
    await deleter.remove('b', [{ key: 'x', recursive: false }, { key: 'd/', recursive: true }], PLAIN);
    expect(removeMany.mock.calls.map((call) => call[1].length)).toEqual([1000, 1000, 501]);
  });

  it('reports what the server refused, as an access error when that is the reason', async () => {
    removeMany.mockResolvedValueOnce([{ key: 'a', versionId: '', code: 'AccessDenied', message: 'Access Denied.' }]);
    await expect(deleter.remove('b', [{ key: 'a', recursive: false }], PLAIN)).rejects.toMatchObject({ status: 403, code: 'AccessDenied', message: 'a: Access Denied.' });
  });

  it('collects the refusals of all batches in one error', async () => {
    all.mockResolvedValue({ folders: [], objects: Array.from({ length: 1001 }, (_unused, index) => listed(`d/${index}`)) });
    const refused = { versionId: '', code: 'InvalidRequest', message: 'Object is WORM protected and cannot be overwritten' };
    removeMany.mockResolvedValueOnce([{ key: 'd/1', ...refused }]).mockResolvedValueOnce([{ key: 'd/1000', ...refused }]);
    await expect(deleter.remove('b', [{ key: 'd/', recursive: true }], PLAIN)).rejects.toMatchObject({
      status: 400,
      code: 'InvalidRequest',
      message: 'd/1: Object is WORM protected and cannot be overwritten (and 1 more)',
    });
  });
});
