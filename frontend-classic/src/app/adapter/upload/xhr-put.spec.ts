// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FakeXhr } from '../testing/fake-xhr';
import { XhrPut } from './xhr-put';

const request = { url: new URL('http://localhost:9000/b/k'), headers: { Authorization: 'sig', 'x-amz-date': 'now' }, body: new Blob(['abc']) };

describe('XhrPut', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('sends the body with the signed headers, reports the progress and gives the etag', async () => {
    FakeXhr.install(() => ({ status: 200, headers: { ETag: '"abc"' }, progress: [1, 3] }));
    const sent: number[] = [];
    const etag = await new XhrPut(request, new AbortController().signal).send((loaded) => sent.push(loaded));
    expect(etag).toBe('"abc"');
    expect(sent).toEqual([1, 3]);
    const [transfer] = FakeXhr.instances;
    expect([transfer.method, transfer.url, transfer.headers, transfer.body]).toEqual(['PUT', 'http://localhost:9000/b/k', request.headers, request.body]);
  });

  it('gives an empty etag when the server sends none', async () => {
    FakeXhr.install(() => ({ status: 200 }));
    expect(await new XhrPut(request, new AbortController().signal).send(() => undefined)).toBe('');
  });

  it('rejects with what the server said when it refuses', async () => {
    FakeXhr.install(() => ({ status: 403, text: '<Error><Code>AccessDenied</Code><Message>Access Denied.</Message></Error>' }));
    await expect(new XhrPut(request, new AbortController().signal).send(() => undefined)).rejects.toMatchObject({ status: 403, code: 'AccessDenied' });
  });

  it('rejects when the connection fails', async () => {
    FakeXhr.install((transfer) => {
      setTimeout(() => transfer.fail());
      return undefined;
    });
    await expect(new XhrPut(request, new AbortController().signal).send(() => undefined)).rejects.toMatchObject({ message: 'The connection to the server failed' });
  });

  it('stops the transfer when it is cancelled, and never starts one that is cancelled already', async () => {
    FakeXhr.install(() => undefined);
    const cancel = new AbortController();
    const running = new XhrPut(request, cancel.signal).send(() => undefined);
    cancel.abort();
    await expect(running).rejects.toMatchObject({ message: 'The upload was cancelled' });
    expect(FakeXhr.instances[0].aborted).toBe(true);
    await expect(new XhrPut(request, cancel.signal).send(() => undefined)).rejects.toMatchObject({ message: 'The upload was cancelled' });
    expect(FakeXhr.instances).toHaveLength(1);
  });
});
