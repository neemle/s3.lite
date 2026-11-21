// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { S3Api } from '../signing/s3-api';
import { S3ObjectApi } from '../signing/s3-object-api';
import { listed } from '../testing/listed-object';
import { ObjectDetailsReader } from './object-details-reader';

describe('ObjectDetailsReader', () => {
  const objectLock = vi.fn();
  const tags = vi.fn();
  const retention = vi.fn();
  const legalHold = vi.fn();

  beforeEach(() => {
    [objectLock, tags, retention, legalHold].forEach((mock) => mock.mockReset());
    tags.mockResolvedValue({ team: 'blue' });
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: S3Api, useValue: { objectLock } },
        { provide: S3ObjectApi, useValue: { tags, retention, legalHold } },
      ],
    });
  });

  it('reads tags, retention and legal hold of each version in a bucket with object lock, and skips delete markers', async () => {
    objectLock.mockResolvedValue({ enabled: true });
    retention.mockResolvedValue({ mode: 'GOVERNANCE', until: '2027-01-01T00:00:00.000Z' });
    legalHold.mockResolvedValue('ON');
    const details = await TestBed.inject(ObjectDetailsReader).read('b', [listed('a', { versionId: 'v1' }), listed('a', { versionId: 'v0', deleteMarker: true })]);
    expect(details).toEqual([{ tags: { team: 'blue' }, retention: { mode: 'GOVERNANCE', until: '2027-01-01T00:00:00.000Z' }, legalHold: 'ON' }, null]);
    expect(tags).toHaveBeenCalledExactlyOnceWith('b', 'a', 'v1');
    expect(retention).toHaveBeenCalledExactlyOnceWith('b', 'a', 'v1');
  });

  it('reads only the tags in a bucket without object lock, and addresses the unversioned object by its key', async () => {
    objectLock.mockResolvedValue({ enabled: false });
    const details = await TestBed.inject(ObjectDetailsReader).read('b', [listed('a')]);
    expect(details).toEqual([{ tags: { team: 'blue' }, retention: null, legalHold: null }]);
    expect(tags).toHaveBeenCalledExactlyOnceWith('b', 'a', undefined);
    expect(retention).not.toHaveBeenCalled();
    expect(legalHold).not.toHaveBeenCalled();
  });
});
