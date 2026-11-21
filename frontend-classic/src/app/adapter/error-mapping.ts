// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpErrorResponse } from '@angular/common/http';
import { ApiError } from './signing/signed-http';

/** The error body of the console API (`ApiError` of the generated models). */
export interface ConsoleErrorBody {
  message: string;
  detailedMessage: string;
}

/** The codes of an S3 answer that refuses the keys themselves: the console treats them as an expired session (401). */
const REFUSED_KEY_CODES = new Set(['InvalidAccessKeyId', 'SignatureDoesNotMatch', 'ExpiredToken', 'InvalidToken']);

/** The admin REST API has no codes, only a message: these are the ones of a refused key (see the recorded fixtures). */
const REFUSED_KEY_MESSAGES = /Access Key Id you provided does not exist|signature we calculated does not match|account is disabled/;

function isRefusedKey(error: ApiError): boolean {
  return error.status === 403 && (REFUSED_KEY_CODES.has(error.code) || REFUSED_KEY_MESSAGES.test(error.message));
}

/** What the console shows when the server cannot be reached at all. */
export const UNREACHABLE_MESSAGE = 'The backend cannot be reached.';

/** Turns whatever a handler threw into the error response the generated client would have got from a console backend. */
export function toErrorResponse(error: unknown, url: string): HttpErrorResponse {
  if (error instanceof ApiError) {
    const status = isRefusedKey(error) ? 401 : error.status;
    return build(status, { message: error.message, detailedMessage: error.code }, url);
  }
  const detail = error instanceof Error ? error.message : String(error);
  return build(0, { message: UNREACHABLE_MESSAGE, detailedMessage: detail }, url);
}

function build(status: number, body: ConsoleErrorBody, url: string): HttpErrorResponse {
  return new HttpErrorResponse({ status, statusText: body.message, url, error: body });
}
