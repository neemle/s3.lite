// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Taken from the signing code of the console in frontend/.
/**
 * AWS Signature Version 4 in the browser (WebCrypto). The same signature authenticates the S3 API and the admin REST API
 * (`/api/v1`) of the server: region and service are `us-east-1` and `s3` for both.
 */

export interface Credentials {
  accessKey: string;
  secretKey: string;
  sessionToken?: string;
}

export interface SignInput {
  method: string;
  url: URL;
  /** Headers that are sent and signed next to `host` and the `x-amz-*` ones (keys in any case). */
  headers?: Record<string, string>;
  /** The hex SHA-256 of the body, or `UNSIGNED-PAYLOAD`. */
  payloadHash: string;
  credentials: Credentials;
  region: string;
  service: string;
  now?: Date;
  /** Leave `x-amz-content-sha256` out of the headers (S3 and this server need it; the test vectors of the signature do not). */
  omitContentHash?: boolean;
}

export const EMPTY_PAYLOAD_HASH = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855';
export const UNSIGNED_PAYLOAD = 'UNSIGNED-PAYLOAD';

const ALGORITHM = 'AWS4-HMAC-SHA256';

const encoder = new TextEncoder();

function bytes(text: string): Uint8Array<ArrayBuffer> {
  return encoder.encode(text);
}

function hex(buffer: ArrayBuffer): string {
  return Array.from(new Uint8Array(buffer), (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/** The hex SHA-256 of a text or of bytes. */
export async function sha256Hex(data: string | BufferSource): Promise<string> {
  const source = typeof data === 'string' ? bytes(data) : data;
  return hex(await crypto.subtle.digest('SHA-256', source));
}

/** The base64 SHA-256 of a text: the value of the `x-amz-checksum-sha256` header, which the server takes in place of Content-MD5. */
export async function sha256Base64(data: string): Promise<string> {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes(data)));
  return btoa(Array.from(digest, (byte) => String.fromCharCode(byte)).join(''));
}

async function hmac(key: BufferSource, data: string): Promise<ArrayBuffer> {
  const imported = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return crypto.subtle.sign('HMAC', imported, bytes(data));
}

async function signingKey(secretKey: string, day: string, region: string, service: string): Promise<ArrayBuffer> {
  const date = await hmac(bytes('AWS4' + secretKey), day);
  const regional = await hmac(date, region);
  const serviced = await hmac(regional, service);
  return hmac(serviced, 'aws4_request');
}

/** RFC 3986 percent-encoding of one component: the unreserved characters stay, everything else is encoded. */
export function encodeComponent(text: string): string {
  return encodeURIComponent(text).replace(/[!'()*]/g, (char) => '%' + char.charCodeAt(0).toString(16).toUpperCase());
}

/** The path of a URL as the server sees it: every segment encoded once, the slashes kept. */
export function encodePath(path: string): string {
  return path.split('/').map(encodeComponent).join('/');
}

function canonicalQuery(entries: [string, string][]): string {
  return entries
    .map(([key, value]) => [encodeComponent(key), encodeComponent(value)] as const)
    .sort(([keyA, valueA], [keyB, valueB]) => (keyA < keyB ? -1 : keyA > keyB ? 1 : valueA < valueB ? -1 : valueA > valueB ? 1 : 0))
    .map(([key, value]) => `${key}=${value}`)
    .join('&');
}

function amzDate(now: Date): string {
  return now.toISOString().replace(/[-:]/g, '').replace(/\.\d{3}Z$/, 'Z');
}

function canonicalRequest(method: string, url: URL, query: [string, string][], headers: Map<string, string>, payloadHash: string): { text: string; signedHeaders: string } {
  const names = [...headers.keys()].sort();
  const canonicalHeaders = names.map((name) => `${name}:${headers.get(name)!.trim().replace(/\s+/g, ' ')}\n`).join('');
  const signedHeaders = names.join(';');
  // The path is taken from the URL as it is written: the browser has already encoded it, once.
  const text = [method.toUpperCase(), url.pathname, canonicalQuery(query), canonicalHeaders, signedHeaders, payloadHash].join('\n');
  return { text, signedHeaders };
}

async function stringToSignOf(date: string, scope: string, request: string): Promise<string> {
  return [ALGORITHM, date, scope, await sha256Hex(request)].join('\n');
}

/**
 * The headers to send with a request: its own `headers`, `x-amz-date`, `x-amz-content-sha256`, the session token when there
 * is one, and `Authorization`. `host` is signed but not returned (a browser sets it).
 */
export async function signHeaders(input: SignInput): Promise<Record<string, string>> {
  const now = input.now ?? new Date();
  const date = amzDate(now);
  const day = date.slice(0, 8);
  const scope = `${day}/${input.region}/${input.service}/aws4_request`;
  const sent: Record<string, string> = { ...input.headers, 'x-amz-date': date };
  if (!input.omitContentHash) {
    sent['x-amz-content-sha256'] = input.payloadHash;
  }
  if (input.credentials.sessionToken) {
    sent['x-amz-security-token'] = input.credentials.sessionToken;
  }
  const signed = new Map<string, string>([['host', input.url.host]]);
  for (const [name, value] of Object.entries(sent)) {
    signed.set(name.toLowerCase(), value);
  }
  const query = [...input.url.searchParams.entries()];
  const { text, signedHeaders } = canonicalRequest(input.method, input.url, query, signed, input.payloadHash);
  const signature = hex(await hmac(await signingKey(input.credentials.secretKey, day, input.region, input.service), await stringToSignOf(date, scope, text)));
  sent['Authorization'] = `${ALGORITHM} Credential=${input.credentials.accessKey}/${scope}, SignedHeaders=${signedHeaders}, Signature=${signature}`;
  return sent;
}

/** A URL that carries its own signature in the query and works for `expires` seconds, for a download the browser streams itself. */
export async function presignUrl(input: Omit<SignInput, 'headers' | 'payloadHash'> & { expires: number }): Promise<string> {
  const now = input.now ?? new Date();
  const date = amzDate(now);
  const day = date.slice(0, 8);
  const scope = `${day}/${input.region}/${input.service}/aws4_request`;
  const url = new URL(input.url);
  url.searchParams.set('X-Amz-Algorithm', ALGORITHM);
  url.searchParams.set('X-Amz-Credential', `${input.credentials.accessKey}/${scope}`);
  url.searchParams.set('X-Amz-Date', date);
  url.searchParams.set('X-Amz-Expires', String(input.expires));
  url.searchParams.set('X-Amz-SignedHeaders', 'host');
  if (input.credentials.sessionToken) {
    url.searchParams.set('X-Amz-Security-Token', input.credentials.sessionToken);
  }
  const query = [...url.searchParams.entries()];
  const { text } = canonicalRequest(input.method, url, query, new Map([['host', url.host]]), UNSIGNED_PAYLOAD);
  const signature = hex(await hmac(await signingKey(input.credentials.secretKey, day, input.region, input.service), await stringToSignOf(date, scope, text)));
  // The signature is appended after the others, as the encoded query the server canonicalizes.
  return `${url.origin}${url.pathname}?${canonicalQuery(query)}&X-Amz-Signature=${signature}`;
}
