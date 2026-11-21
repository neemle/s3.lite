// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import deleteOk from '../fixtures/s3/delete-ok.json';
import deleteRefused from '../fixtures/s3/delete-refused.json';
import head from '../fixtures/s3/head-object.json';
import legalHold from '../fixtures/s3/legal-hold.json';
import legalHoldMissing from '../fixtures/s3/legal-hold-missing.json';
import retention from '../fixtures/s3/retention.json';
import retentionMissing from '../fixtures/s3/retention-missing.json';
import tagging from '../fixtures/s3/tagging.json';
import taggingBadValue from '../fixtures/s3/tagging-bad-value.json';
import { FetchStub, RecordedReply, signInForTest } from '../testing/stub-fetch';
import { CredentialStore } from './credential-store';
import { DOWNLOAD_LINK_SECONDS, MAX_LINK_SECONDS, S3ObjectApi } from './s3-object-api';

const OK: RecordedReply = { status: 200, body: '' };

function headResponse(lines: string): Response {
  return new Response(null, { status: 200, headers: Object.fromEntries(lines.split('\n').map((line) => [line.slice(0, line.indexOf(':')), line.slice(line.indexOf(':') + 2)])) });
}

describe('S3ObjectApi', () => {
  let api: S3ObjectApi;

  beforeEach(() => {
    signInForTest();
    api = TestBed.inject(S3ObjectApi);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('reads the system headers and the custom metadata of a version (recorded HEAD)', async () => {
    const stub = new FetchStub(() => headResponse(head.headers));
    const result = await api.head('fx-ver', 'meta.txt', 'v1');
    expect(stub.calls[0]).toMatchObject({ method: 'HEAD', target: '/fx-ver/meta.txt?versionId=v1' });
    expect(result.metadata).toEqual({ color: 'red' });
    expect(result.headers).toMatchObject({ 'content-type': 'text/plain', 'x-amz-tagging-count': '1' });
    expect(result.headers['etag']).toBeUndefined();
  });

  it('reads the bytes of an object', async () => {
    const stub = new FetchStub([{ status: 200, body: 'bee' }]);
    expect(await (await api.read('b', 'dir/my file.txt')).text()).toBe('bee');
    expect(stub.calls[0].target).toBe('/b/dir/my%20file.txt');
  });

  it('reads the tags (recorded) and replaces them', async () => {
    const stub = new FetchStub([tagging, OK]);
    expect(await api.tags('b', 'k', 'v1')).toEqual({ env: 'prod', team: 'blue' });
    await api.setTags('b', 'k', { a: 'b' });
    expect(stub.calls[1]).toMatchObject({ method: 'PUT', target: '/b/k?tagging=', body: expect.stringContaining('<Key>a</Key>') });
    expect(stub.calls[1].headers['x-amz-checksum-sha256']).toBeTruthy();
  });

  it('removes the tag set when there are no tags', async () => {
    const stub = new FetchStub([{ status: 204, body: '' }]);
    await api.setTags('b', 'k', {}, 'v1');
    expect(stub.calls[0]).toMatchObject({ method: 'DELETE', target: '/b/k?tagging=&versionId=v1' });
  });

  it('refuses a tag the server does not take (recorded)', async () => {
    new FetchStub([taggingBadValue]);
    await expect(api.setTags('b', 'k', { k: 'a & b' })).rejects.toMatchObject({ status: 400, code: 'InvalidTag' });
  });

  it('reads the retention (recorded), none when the version has none, and fails on other errors', async () => {
    new FetchStub([retention, retentionMissing, { status: 403, body: '<Error><Code>AccessDenied</Code><Message>no</Message></Error>' }]);
    expect(await api.retention('b', 'k')).toEqual({ mode: 'GOVERNANCE', until: '2027-03-04T05:06:07.000Z' });
    expect(await api.retention('b', 'k')).toBeNull();
    await expect(api.retention('b', 'k')).rejects.toMatchObject({ status: 403 });
  });

  it('sets the retention and clears it, with the governance bypass when asked', async () => {
    const stub = new FetchStub([OK, OK]);
    await api.setRetention('b', 'k', { mode: 'COMPLIANCE', until: '2027-01-01T00:00:00.000Z' }, { versionId: 'v1', bypass: false });
    await api.setRetention('b', 'k', undefined, { bypass: true });
    expect(stub.calls[0]).toMatchObject({ target: '/b/k?retention=&versionId=v1', body: expect.stringContaining('<Mode>COMPLIANCE</Mode>') });
    expect(stub.calls[0].headers['x-amz-bypass-governance-retention']).toBeUndefined();
    expect(stub.calls[1].headers['x-amz-bypass-governance-retention']).toBe('true');
    expect(stub.calls[1].body).toBe('<Retention xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></Retention>');
  });

  it('reads the legal hold (recorded), off when the version has none, and fails on other errors', async () => {
    new FetchStub([legalHold, legalHoldMissing, { status: 500, body: 'boom' }]);
    expect(await api.legalHold('b', 'k')).toBe('ON');
    expect(await api.legalHold('b', 'k', 'v1')).toBe('OFF');
    await expect(api.legalHold('b', 'k')).rejects.toMatchObject({ status: 500 });
  });

  it('sets the legal hold', async () => {
    const stub = new FetchStub([OK]);
    await api.setLegalHold('b', 'k', true, 'v1');
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b/k?legal-hold=&versionId=v1', body: expect.stringContaining('<Status>ON</Status>') });
  });

  it('deletes many objects in one call and returns what was refused (recorded answers)', async () => {
    const stub = new FetchStub([deleteOk, deleteRefused]);
    expect(await api.removeMany('b', [{ key: 'a' }], false)).toEqual([]);
    const refused = await api.removeMany('b', [{ key: 'lock.txt', versionId: 'v' }], true);
    expect(refused).toMatchObject([{ key: 'lock.txt', code: 'InvalidRequest' }]);
    expect(stub.calls[0]).toMatchObject({ method: 'POST', target: '/b?delete=', body: expect.stringContaining('<Key>a</Key>') });
    expect(stub.calls[0].headers['x-amz-checksum-sha256']).toBeTruthy();
    expect(stub.calls[0].headers['x-amz-bypass-governance-retention']).toBeUndefined();
    expect(stub.calls[1].headers['x-amz-bypass-governance-retention']).toBe('true');
  });

  it('restores a version by copying it over the key', async () => {
    const stub = new FetchStub([OK]);
    await api.restore('b', 'dir/a b.txt', 'v 1');
    expect(stub.calls[0]).toMatchObject({ method: 'PUT', target: '/b/dir/a%20b.txt' });
    expect(stub.calls[0].headers['x-amz-copy-source']).toBe('/b/dir/a%20b.txt?versionId=v%201');
  });

  describe('link', () => {
    it('signs a link that works for the given time, and can name the file and the version', async () => {
      const link = new URL(await api.link('b', 'dir/a b.txt', { seconds: 600, versionId: 'v1', saveAs: 'a b.txt' }));
      expect(link.origin + link.pathname).toBe('http://localhost:9000/b/dir/a%20b.txt');
      expect(link.searchParams.get('X-Amz-Expires')).toBe('600');
      expect(link.searchParams.get('versionId')).toBe('v1');
      expect(link.searchParams.get('response-content-disposition')).toBe("attachment; filename*=UTF-8''a%20b.txt");
      expect(link.searchParams.get('X-Amz-Signature')).toMatch(/^[0-9a-f]{64}$/);
    });

    it('is a plain link without the extras', async () => {
      const link = new URL(await api.link('b', 'k', { seconds: MAX_LINK_SECONDS }));
      expect([...link.searchParams.keys()]).not.toContain('versionId');
      expect([...link.searchParams.keys()]).not.toContain('response-content-disposition');
      expect(DOWNLOAD_LINK_SECONDS).toBeLessThan(MAX_LINK_SECONDS);
    });

    it('needs a signed in user', async () => {
      TestBed.inject(CredentialStore).signOut();
      await expect(api.link('b', 'k', { seconds: 60 })).rejects.toMatchObject({ status: 401 });
    });
  });
});
