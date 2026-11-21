// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CredentialStore } from './credential-store';
import { ApiError, MAX_HASHED_BODY, SignedHttp, describeError, queryString } from './signed-http';

describe('describeError', () => {
  it('reads the error of the admin API', () => {
    const error = describeError(403, '{"error":"access denied"}');
    expect(error).toBeInstanceOf(ApiError);
    expect([error.status, error.message, error.code]).toEqual([403, 'access denied', '']);
  });

  it('reads the error of S3', () => {
    const error = describeError(404, '<Error><Code>NoSuchBucket</Code><Message>The bucket does not exist</Message></Error>');
    expect([error.status, error.message, error.code]).toEqual([404, 'The bucket does not exist', 'NoSuchBucket']);
  });

  it('reads a JSON error that has a message or a code instead of an error text', () => {
    expect(describeError(400, '{"message":"bad","code":"Bad"}')).toMatchObject({ message: 'bad', code: 'Bad' });
    expect(describeError(400, '{"other":1}').message).toBe('{"other":1}');
  });

  it('keeps the text of an answer it cannot read, or says the status', () => {
    expect(describeError(500, 'boom').message).toBe('boom');
    expect(describeError(502, '{broken').message).toBe('{broken');
    expect(describeError(503, '').message).toBe('the server answered 503');
    expect(describeError(500, '<html>').message).toBe('<html>');
  });
});

describe('queryString', () => {
  it('encodes and sorts the values and leaves out the ones that are not set', () => {
    expect(queryString({ prefix: 'my dir/', 'list-type': 2, token: undefined, flag: true })).toBe('flag=true&list-type=2&prefix=my%20dir%2F');
    expect(queryString(undefined)).toBe('');
  });
});

describe('SignedHttp', () => {
  let http: SignedHttp;
  let fetched: { url: string; init: RequestInit }[];

  beforeEach(() => {
    sessionStorage.clear();
    TestBed.resetTestingModule();
    TestBed.inject(CredentialStore).signIn({ accessKey: 'AK', secretKey: 'SK', endpoint: 'http://localhost:9000', region: 'us-east-1' });
    http = TestBed.inject(SignedHttp);
    fetched = [];
  });

  afterEach(() => vi.unstubAllGlobals());

  function answer(status: number, body: string): void {
    vi.stubGlobal('fetch', async (url: URL, init: RequestInit) => {
      fetched.push({ url: String(url), init });
      return new Response(body, { status });
    });
  }

  it('signs a call with the session and sends it', async () => {
    answer(200, '{"a":1}');
    expect(await http.json('GET', '/api/v1/info', { query: { b: 2 } })).toEqual({ a: 1 });
    expect(fetched[0].url).toBe('http://localhost:9000/api/v1/info?b=2');
    const headers = fetched[0].init.headers as Record<string, string>;
    expect(headers['Authorization']).toMatch(/^AWS4-HMAC-SHA256 Credential=AK\/\d{8}\/us-east-1\/s3\/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=[0-9a-f]{64}$/);
    expect(headers['x-amz-content-sha256']).toBe('e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
  });

  it('sends a JSON body with its hash and type, and reads an empty answer as nothing', async () => {
    answer(200, '');
    expect(await http.json('PUT', '/api/v1/users/bob', { body: { secretKey: 'x' } })).toBeUndefined();
    const headers = fetched[0].init.headers as Record<string, string>;
    expect(headers['content-type']).toBe('application/json');
    expect(fetched[0].init.body).toBe('{"secretKey":"x"}');
    expect(headers['x-amz-content-sha256']).toMatch(/^[0-9a-f]{64}$/);
  });

  it('hashes a blob body and encodes the path', async () => {
    answer(200, '');
    await http.send('PUT', '/photos/my cat.png', { body: new Blob(['abc']) });
    expect(fetched[0].url).toBe('http://localhost:9000/photos/my%20cat.png');
    expect((fetched[0].init.headers as Record<string, string>)['x-amz-content-sha256']).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  });

  it('takes the hash of the caller as it is', async () => {
    answer(200, '');
    await http.send('PUT', '/b/k', { body: 'x', payloadHash: 'UNSIGNED-PAYLOAD' });
    expect((fetched[0].init.headers as Record<string, string>)['x-amz-content-sha256']).toBe('UNSIGNED-PAYLOAD');
  });

  it('throws what the server answered when it refuses', async () => {
    answer(403, '<Error><Code>AccessDenied</Code><Message>Access Denied.</Message></Error>');
    await expect(http.send('GET', '/b')).rejects.toMatchObject({ status: 403, code: 'AccessDenied', message: 'Access Denied.' });
  });

  it('sends an XML body with the checksum the server asks for, and lets the caller override a header', async () => {
    answer(200, '');
    await http.sendXml('PUT', '/b?versioning', { xml: '<a/>', headers: { 'x-amz-bypass-governance-retention': 'true' } });
    const headers = fetched[0].init.headers as Record<string, string>;
    expect(headers['content-type']).toBe('application/xml');
    expect(headers['x-amz-checksum-sha256']).toBe('KRFDY/dJoCJraYjdo8okkqlUEXq2tfOCcGwgMA2rwHk=');
    expect(headers['x-amz-sdk-checksum-algorithm']).toBe('SHA256');
    expect(headers['x-amz-bypass-governance-retention']).toBe('true');
    expect(fetched[0].init.body).toBe('<a/>');
  });

  it('knows the S3 code of an error', () => {
    expect(ApiError.hasCode(new ApiError(404, 'm', 'NoSuchKey'), 'NoSuchKey')).toBe(true);
    expect(ApiError.hasCode(new ApiError(404, 'm', 'Other'), 'NoSuchKey')).toBe(false);
    expect(ApiError.hasCode(new Error('x'), 'NoSuchKey')).toBe(false);
  });

  it('refuses to call when nobody is signed in', async () => {
    TestBed.inject(CredentialStore).signOut();
    await expect(http.send('GET', '/')).rejects.toMatchObject({ status: 401 });
  });
});

describe('SignedHttp with a body', () => {
  beforeEach(() => {
    sessionStorage.clear();
    TestBed.resetTestingModule();
    TestBed.inject(CredentialStore).signIn({ accessKey: 'AK', secretKey: 'SK', endpoint: 'http://localhost:9000', region: 'us-east-1' });
  });

  it('hashes a small blob and leaves a big one unsigned', async () => {
    const http = TestBed.inject(SignedHttp);
    const small = await http.prepare('PUT', '/b/k', { body: new Blob(['abc']) });
    expect(small.headers['x-amz-content-sha256']).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
    const big = await http.prepare('PUT', '/b/k', { body: { size: MAX_HASHED_BODY + 1 } as Blob });
    expect(big.headers['x-amz-content-sha256']).toBe('UNSIGNED-PAYLOAD');
  });
});
