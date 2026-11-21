// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
import { describe, expect, it } from 'vitest';
import { EMPTY_PAYLOAD_HASH, UNSIGNED_PAYLOAD, encodeComponent, encodePath, presignUrl, sha256Base64, sha256Hex, signHeaders } from './sigv4';

// The examples of the AWS documentation (the signature test suite and the S3 query authentication example).
const EXAMPLE = { accessKey: 'AKIDEXAMPLE', secretKey: 'wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY' };
const S3_EXAMPLE = { accessKey: 'AKIAIOSFODNN7EXAMPLE', secretKey: 'wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY' };

describe('sigv4', () => {
  it('hashes a text and bytes with SHA-256', async () => {
    expect(await sha256Hex('')).toBe(EMPTY_PAYLOAD_HASH);
    expect(await sha256Hex(new TextEncoder().encode('abc'))).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  });

  it('signs the get-vanilla request of the AWS signature test suite', async () => {
    const headers = await signHeaders({
      method: 'GET',
      url: new URL('https://example.amazonaws.com/'),
      payloadHash: EMPTY_PAYLOAD_HASH,
      credentials: EXAMPLE,
      region: 'us-east-1',
      service: 'service',
      now: new Date('2015-08-30T12:36:00Z'),
      omitContentHash: true,
    });
    expect(headers['x-amz-date']).toBe('20150830T123600Z');
    expect(headers['Authorization']).toBe(
      'AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31',
    );
  });

  it('presigns the GET object example of the S3 documentation', async () => {
    const url = await presignUrl({
      method: 'GET',
      url: new URL('https://examplebucket.s3.amazonaws.com/test.txt'),
      credentials: S3_EXAMPLE,
      region: 'us-east-1',
      service: 's3',
      expires: 86400,
      now: new Date('2013-05-24T00:00:00Z'),
    });
    expect(url).toBe(
      'https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404',
    );
  });

  it('sends the content hash and the session token and signs them', async () => {
    const headers = await signHeaders({
      method: 'PUT',
      url: new URL('http://localhost:9000/photos/cat.png?versionId=1'),
      headers: { 'Content-Type': 'image/png' },
      payloadHash: UNSIGNED_PAYLOAD,
      credentials: { ...EXAMPLE, sessionToken: 'token' },
      region: 'us-east-1',
      service: 's3',
      now: new Date('2024-01-02T03:04:05Z'),
    });
    expect(headers['x-amz-content-sha256']).toBe(UNSIGNED_PAYLOAD);
    expect(headers['x-amz-security-token']).toBe('token');
    expect(headers['Content-Type']).toBe('image/png');
    expect(headers['Authorization']).toMatch(/^AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE\/20240102\/us-east-1\/s3\/aws4_request, SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature=[0-9a-f]{64}$/);
  });

  it('changes the signature with the secret, the method and the query', async () => {
    const base = { url: new URL('http://localhost:9000/b?x=1'), payloadHash: EMPTY_PAYLOAD_HASH, credentials: EXAMPLE, region: 'us-east-1', service: 's3', now: new Date('2024-01-02T03:04:05Z') };
    const signatureOf = async (change: object) => (await signHeaders({ method: 'GET', ...base, ...change }))['Authorization'];
    const first = await signatureOf({});
    expect(await signatureOf({})).toBe(first);
    expect(await signatureOf({ method: 'PUT' })).not.toBe(first);
    expect(await signatureOf({ url: new URL('http://localhost:9000/b?x=2') })).not.toBe(first);
    expect(await signatureOf({ credentials: { ...EXAMPLE, secretKey: 'other' } })).not.toBe(first);
  });

  it('uses the current time when none is given', async () => {
    const headers = await signHeaders({ method: 'GET', url: new URL('http://localhost/'), payloadHash: EMPTY_PAYLOAD_HASH, credentials: EXAMPLE, region: 'us-east-1', service: 's3' });
    expect(headers['x-amz-date']).toMatch(/^\d{8}T\d{6}Z$/);
  });

  it('encodes what S3 encodes and keeps the slashes of a path', () => {
    expect(encodeComponent("a b!'()*~_-.")).toBe('a%20b%21%27%28%29%2A~_-.');
    expect(encodePath('/photos/my cat (1).png')).toBe('/photos/my%20cat%20%281%29.png');
    expect(encodePath('/')).toBe('/');
  });
});

describe('the parts of a signature that are optional', () => {
  const base = { url: new URL('http://localhost:9000/b/k'), credentials: EXAMPLE, region: 'us-east-1', service: 's3', now: new Date('2024-01-02T03:04:05Z') };

  it('gives the base64 SHA-256 of a text, the value of the checksum header', async () => {
    expect(await sha256Base64('abc')).toBe('ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=');
  });

  it('leaves the content hash out of the headers when asked to', async () => {
    const headers = await signHeaders({ method: 'GET', ...base, payloadHash: EMPTY_PAYLOAD_HASH, omitContentHash: true });
    expect(headers['x-amz-content-sha256']).toBeUndefined();
    expect(headers['Authorization']).toContain('SignedHeaders=host;x-amz-date,');
  });

  it('signs the session token of temporary keys in a link as well', async () => {
    const link = await presignUrl({ method: 'GET', ...base, credentials: { ...EXAMPLE, sessionToken: 'TOKEN' }, expires: 60 });
    expect(link).toContain('X-Amz-Security-Token=TOKEN');
    expect(await presignUrl({ method: 'GET', ...base, expires: 60 })).not.toContain('X-Amz-Security-Token');
  });

  it('uses the current time for a link when none is given', async () => {
    const link = await presignUrl({ method: 'GET', url: base.url, credentials: EXAMPLE, region: 'us-east-1', service: 's3', expires: 60 });
    expect(link).toMatch(/X-Amz-Date=\d{8}T\d{6}Z/);
  });

  it('sorts the query by key, then by value, so the order of the parameters does not matter', async () => {
    const signatureOf = async (query: string) =>
      (await signHeaders({ method: 'GET', ...base, url: new URL(`http://localhost:9000/b?${query}`), payloadHash: EMPTY_PAYLOAD_HASH }))['Authorization'];
    expect(await signatureOf('a=2&b=0&a=1&a=1')).toBe(await signatureOf('a=1&a=1&a=2&b=0'));
    expect(await signatureOf('a=1&b=0')).not.toBe(await signatureOf('a=1&b=1'));
  });
});
