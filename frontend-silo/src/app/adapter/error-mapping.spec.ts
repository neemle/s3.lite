// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import denied from './fixtures/error-denied.json';
import badSecret from './fixtures/error-bad-secret.json';
import unknownKey from './fixtures/error-unknown-key.json';
import { UNREACHABLE_MESSAGE, toErrorResponse } from './error-mapping';
import { ApiError, describeError } from './signing/signed-http';

const URL = '/_console/console-api/session';

/** The error the signed client builds from a recorded answer of the live server. */
function recorded(fixture: { status: number; body: { error: string } }): ApiError {
  return describeError(fixture.status, JSON.stringify(fixture.body));
}

describe('toErrorResponse', () => {
  it('keeps the status and gives the old ApiError body', () => {
    const response = toErrorResponse(new ApiError(404, 'no such bucket', 'NoSuchBucket'), URL);
    expect(response.status).toBe(404);
    expect(response.url).toBe(URL);
    expect(response.error).toEqual({ message: 'no such bucket', detailedMessage: 'NoSuchBucket' });
  });

  it('keeps a refusal for lack of permission as 403', () => {
    const response = toErrorResponse(recorded(denied), URL);
    expect([response.status, response.error.message]).toEqual([403, 'Access Denied.']);
  });

  it('turns a refused key (recorded answers of the server) into 401, the end of the session', () => {
    expect(toErrorResponse(recorded(badSecret), URL).status).toBe(401);
    expect(toErrorResponse(recorded(unknownKey), URL).status).toBe(401);
    expect(toErrorResponse(describeError(403, '{"error":"Your account is disabled; please contact your administrator."}'), URL).status).toBe(401);
    expect(toErrorResponse(new ApiError(403, 'expired', 'ExpiredToken'), URL).status).toBe(401);
  });

  it('says the backend cannot be reached for a failure that is no answer of the server', () => {
    const response = toErrorResponse(new TypeError('Failed to fetch'), URL);
    expect(response.status).toBe(0);
    expect(response.error).toEqual({ message: UNREACHABLE_MESSAGE, detailedMessage: 'Failed to fetch' });
    expect(toErrorResponse('boom', URL).error.detailedMessage).toBe('boom');
  });
});
