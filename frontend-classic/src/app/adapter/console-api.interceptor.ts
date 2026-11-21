// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';
import { ConsoleApiRouter } from './console-api-router';

/**
 * Answers the requests of the generated API client itself. It must be the LAST interceptor of the chain: it plays the part
 * of the backend, so the interceptors before it still see the errors (401 sends the user to the login page).
 */
export const consoleApiInterceptor: HttpInterceptorFn = (request, next) => {
  const router = inject(ConsoleApiRouter);
  return router.serves(request) ? router.answer(request) : next(request);
};
