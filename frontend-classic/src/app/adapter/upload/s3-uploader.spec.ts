// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { firstValueFrom, lastValueFrom, toArray } from 'rxjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import initiate from '../fixtures/s3/multipart-initiate.json';
import { FakeXhr, XhrAnswer } from '../testing/fake-xhr';
import { FetchStub, signInForTest } from '../testing/stub-fetch';
import { S3Uploader, UPLOAD_LIMITS } from './s3-uploader';

const COMPLETE = { status: 200, body: '<CompleteMultipartUploadResult/>' };
const NOTHING = { status: 204, body: '' };

function fileOf(size: number, type = 'text/plain'): File {
  return new File([new Uint8Array(size)], 'f.bin', { type });
}

/** The part number a request carries. */
function partOf(request: FakeXhr): number {
  return Number(new URL(request.url).searchParams.get('partNumber'));
}

describe('S3Uploader', () => {
  let uploader: S3Uploader;

  beforeEach(() => {
    signInForTest([{ provide: UPLOAD_LIMITS, useValue: { multipartThreshold: 9, partSize: 4, parallelParts: 2, maxParts: 100 } }]);
    uploader = TestBed.inject(S3Uploader);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('cuts uploads of 100 MiB and more into parts of 16 MiB, three at a time, by default', () => {
    signInForTest();
    expect(TestBed.inject(UPLOAD_LIMITS)).toEqual({ multipartThreshold: 104857600, partSize: 16777216, parallelParts: 3, maxParts: 10000 });
  });

  describe('a small file', () => {
    it('goes out in one signed PUT and reports the progress up to 100', async () => {
      FakeXhr.install(() => ({ status: 200, progress: [4, 8] }));
      const percents = await lastValueFrom(uploader.upload('b', 'dir/f.txt', fileOf(8)).pipe(toArray()));
      expect(percents).toEqual([50, 99, 100]);
      const [put] = FakeXhr.instances;
      expect(put.method).toBe('PUT');
      expect(put.url).toBe('http://localhost:9000/b/dir/f.txt');
      expect(put.headers['content-type']).toBe('text/plain');
      expect(put.headers['x-amz-content-sha256']).toMatch(/^[0-9a-f]{64}$/);
      expect(put.headers['Authorization']).toContain('AWS4-HMAC-SHA256');
    });

    it('sends no content type for a file that has none, and reports 0 for an empty one', async () => {
      FakeXhr.install(() => ({ status: 200, progress: [0] }));
      const percents = await lastValueFrom(uploader.upload('b', 'empty', fileOf(0, '')).pipe(toArray()));
      expect(percents).toEqual([0, 100]);
      expect(FakeXhr.instances[0].headers['content-type']).toBeUndefined();
    });

    it('fails with the answer of the server', async () => {
      FakeXhr.install(() => ({ status: 403, text: '<Error><Code>AccessDenied</Code><Message>Access Denied.</Message></Error>' }));
      await expect(lastValueFrom(uploader.upload('b', 'k', fileOf(3)))).rejects.toMatchObject({ status: 403, code: 'AccessDenied' });
    });

    it('stops when nobody listens any more', async () => {
      FakeXhr.install(() => undefined);
      const subscription = uploader.upload('b', 'k', fileOf(3)).subscribe({ error: () => undefined });
      await vi.waitFor(() => expect(FakeXhr.instances).toHaveLength(1));
      subscription.unsubscribe();
      expect(FakeXhr.instances[0].aborted).toBe(true);
    });
  });

  describe('a big file', () => {
    function answerParts(extra?: (request: FakeXhr) => XhrAnswer | undefined): (request: FakeXhr) => XhrAnswer | undefined {
      return (request) => extra?.(request) ?? { status: 200, headers: { ETag: `"etag-${partOf(request)}"` }, progress: [request.body instanceof Blob ? request.body.size : 0] };
    }

    it('is cut into parts that go out two at a time, then completed with their etags in order', async () => {
      const stub = new FetchStub([initiate, COMPLETE]);
      FakeXhr.install(answerParts());
      const percents = await lastValueFrom(uploader.upload('b', 'big.bin', fileOf(10, '')).pipe(toArray()));
      expect(percents.at(-1)).toBe(100);
      expect(Math.max(...percents.slice(0, -1))).toBeLessThanOrEqual(99);
      expect(FakeXhr.instances.map(partOf).sort()).toEqual([1, 2, 3]);
      expect(FakeXhr.instances.map((request) => (request.body as Blob).size).sort()).toEqual([2, 4, 4]);
      expect(stub.calls.map((call) => [call.method, call.target.split('?')[0], call.target.includes('uploads=') ? 'uploads' : 'uploadId'])).toEqual([
        ['POST', '/b/big.bin', 'uploads'],
        ['POST', '/b/big.bin', 'uploadId'],
      ]);
      expect(stub.calls[0].headers['content-type']).toBeUndefined();
      const complete = stub.calls[1];
      expect(complete.body).toBe(
        '<CompleteMultipartUpload xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Part><PartNumber>1</PartNumber><ETag>&quot;etag-1&quot;</ETag></Part><Part><PartNumber>2</PartNumber><ETag>&quot;etag-2&quot;</ETag></Part><Part><PartNumber>3</PartNumber><ETag>&quot;etag-3&quot;</ETag></Part></CompleteMultipartUpload>',
      );
      // On this call the checksum header would mean the checksum of the whole object, so it is not sent.
      expect(complete.headers['x-amz-checksum-sha256']).toBeUndefined();
    });

    it('takes the type of the file for the object', async () => {
      const stub = new FetchStub([initiate, COMPLETE]);
      FakeXhr.install(answerParts());
      await lastValueFrom(uploader.upload('b', 'big.bin', fileOf(10)));
      expect(stub.calls[0].headers['content-type']).toBe('text/plain');
    });

    it('makes the parts bigger when the file would need more parts than S3 takes', async () => {
      new FetchStub([initiate, COMPLETE]);
      FakeXhr.install(answerParts());
      signInForTest([{ provide: UPLOAD_LIMITS, useValue: { multipartThreshold: 9, partSize: 1, parallelParts: 5, maxParts: 2 } }]);
      await lastValueFrom(TestBed.inject(S3Uploader).upload('b', 'big.bin', fileOf(11)));
      expect(FakeXhr.instances.map((request) => (request.body as Blob).size).sort()).toEqual([5, 6]);
    });

    it('throws the upload away when a part fails, and says why', async () => {
      const stub = new FetchStub([initiate, NOTHING]);
      FakeXhr.install(answerParts((request) => (partOf(request) === 2 ? { status: 500, text: '<Error><Code>InternalError</Code><Message>boom</Message></Error>' } : undefined)));
      await expect(lastValueFrom(uploader.upload('b', 'big.bin', fileOf(10)))).rejects.toMatchObject({ status: 500, code: 'InternalError' });
      expect(stub.calls.map((call) => call.method)).toEqual(['POST', 'DELETE']);
      expect(stub.calls[1].target).toMatch(/^\/b\/big\.bin\?uploadId=/);
    });

    it('does not complain when throwing the upload away fails too', async () => {
      new FetchStub([initiate, { status: 500, body: 'again' }]);
      FakeXhr.install(answerParts((request) => (partOf(request) === 1 ? { status: 403, text: '<Error><Code>AccessDenied</Code><Message>no</Message></Error>' } : undefined)));
      await expect(lastValueFrom(uploader.upload('b', 'big.bin', fileOf(10)))).rejects.toMatchObject({ code: 'AccessDenied' });
    });

    it('throws the upload away and stops the parts when nobody listens any more', async () => {
      const stub = new FetchStub([initiate, NOTHING]);
      FakeXhr.install(() => undefined);
      const subscription = uploader.upload('b', 'big.bin', fileOf(10)).subscribe({ error: () => undefined });
      await vi.waitFor(() => expect(FakeXhr.instances).toHaveLength(2));
      subscription.unsubscribe();
      await vi.waitFor(() => expect(stub.calls.map((call) => call.method)).toEqual(['POST', 'DELETE']));
      expect(FakeXhr.instances.every((request) => request.aborted)).toBe(true);
    });

    it('fails when the upload cannot even be created', async () => {
      new FetchStub([{ status: 403, body: '<Error><Code>AccessDenied</Code><Message>no</Message></Error>' }]);
      FakeXhr.install(answerParts());
      await expect(firstValueFrom(uploader.upload('b', 'big.bin', fileOf(10)))).rejects.toMatchObject({ code: 'AccessDenied' });
      expect(FakeXhr.instances).toHaveLength(0);
    });
  });
});
