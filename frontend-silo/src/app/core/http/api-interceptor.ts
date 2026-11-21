// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
import { HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';
import { Router } from '@angular/router';
import { catchError, throwError } from 'rxjs';
import { RedirectPath } from '../auth/redirect-path';
import { SessionStore } from '../auth/session-store';
import { toApiFailure } from './api-failure';

/** Auth endpoints answer 401 as part of normal flow; they must not trigger the expiry redirect. */
const AUTH_ENDPOINT = /\/(login|logout|session)$/;

/** Normalises errors to ApiFailure and sends expired sessions to /login. The console API interceptor behind it answers the calls. */
export const apiInterceptor: HttpInterceptorFn = (req, next) => {
  const router = inject(Router);
  const redirect = inject(RedirectPath);
  const session = inject(SessionStore);

  return next(req).pipe(
    catchError((error: unknown) => {
      const failure = toApiFailure(error);
      if (failure.status === 401 && !AUTH_ENDPOINT.test(req.url)) {
        redirect.remember(router.url);
        session.expire();
        void router.navigate(['/login']);
      }
      return throwError(() => failure);
    }),
  );
};
