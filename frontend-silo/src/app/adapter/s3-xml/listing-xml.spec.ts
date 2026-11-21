// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import empty from '../fixtures/s3/list-objects-empty.json';
import page1 from '../fixtures/s3/list-objects-page-1.json';
import page2 from '../fixtures/s3/list-objects-page-2.json';
import prefixed from '../fixtures/s3/list-objects-prefix.json';
import versions from '../fixtures/s3/list-versions.json';
import versionsPage1 from '../fixtures/s3/list-versions-page-1.json';
import { ListingXml } from './listing-xml';

describe('ListingXml.parseObjects (recorded ListObjectsV2 answers)', () => {
  it('reads the folders of a page that is cut and the token of the next page', () => {
    const page = ListingXml.parseObjects(page1.body);
    expect(page.folders).toEqual(['docs/']);
    expect(page.objects).toEqual([]);
    expect(page.next).toEqual({ 'continuation-token': expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) });
  });

  it('reads the objects of the last page: key, size, date and the etag without its quotes', () => {
    const page = ListingXml.parseObjects(page2.body);
    expect(page.next).toBeUndefined();
    expect(page.objects[0]).toEqual({ key: 'top.txt', versionId: '', latest: false, deleteMarker: false, size: 3, modified: expect.stringMatching(/^2026-11-21T/), etag: expect.stringMatching(/^[0-9a-f]{32}$/) });
    expect(ListingXml.parseObjects(prefixed.body).objects.map((object) => object.key)).toEqual(['docs/a.txt', 'docs/b.txt']);
  });

  it('reads an empty listing', () => {
    expect(ListingXml.parseObjects(empty.body)).toEqual({ folders: [], objects: [], next: undefined });
  });

  it('has no next page when a token comes without the flag, and defaults what is left out', () => {
    expect(ListingXml.parseObjects('<ListBucketResult><NextContinuationToken>x</NextContinuationToken></ListBucketResult>').next).toBeUndefined();
    expect(ListingXml.parseObjects('<ListBucketResult><Contents><Key>k</Key></Contents></ListBucketResult>').objects[0]).toMatchObject({ size: 0, modified: '', etag: '' });
  });
});

describe('ListingXml.parseVersions (recorded ListObjectVersions answers)', () => {
  it('reads versions and delete markers together, newest first inside a key, with the folders', () => {
    const page = ListingXml.parseVersions(versions.body);
    expect(page.folders).toEqual(['docs/']);
    expect(page.next).toBeUndefined();
    const gone = page.objects.filter((object) => object.key === 'gone.txt');
    expect(gone.map((object) => [object.deleteMarker, object.latest])).toEqual([
      [true, true],
      [false, false],
    ]);
    expect(gone[0].versionId).toMatch(/^[0-9a-f-]{36}$/);
    expect(gone[1]).toMatchObject({ size: 3, etag: expect.stringMatching(/^[0-9a-f]{32}$/) });
  });

  it('gives the markers of the next page', () => {
    const page = ListingXml.parseVersions(versionsPage1.body);
    expect(page.next).toEqual({ 'key-marker': expect.stringContaining('docs/a.txt'), 'version-id-marker': expect.stringMatching(/^[0-9a-f-]{36}$/) });
    expect(page.objects.map((object) => object.key)).toEqual(['docs/a.txt', 'docs/a.txt']);
  });

  it('works without a version marker, and orders other keys by name', () => {
    const page = ListingXml.parseVersions(
      '<ListVersionsResult><IsTruncated>true</IsTruncated><NextKeyMarker>b</NextKeyMarker><Version><Key>b</Key></Version><Version><Key>a</Key></Version></ListVersionsResult>',
    );
    expect(page.next).toEqual({ 'key-marker': 'b' });
    expect(page.objects.map((object) => object.key)).toEqual(['a', 'b']);
  });
});
