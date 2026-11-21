// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpMethod, Route } from './console-call';
import { ApiError } from './signing/signed-http';

/** An operation of the generated client that no handler serves yet: it answers 501 and says which one. */
export function unsupported(operation: string, method: HttpMethod, pattern: string, reason?: string): Route {
  return {
    operation,
    method,
    pattern,
    handler: () => Promise.reject(new ApiError(501, reason ?? `${operation} is not available in this console yet`)),
  };
}
