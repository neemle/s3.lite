import { HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';
import { Router } from '@angular/router';
import { catchError, throwError } from 'rxjs';
import { RedirectPath } from '../auth/redirect-path';
import { SessionStore } from '../auth/session-store';
import { toApiFailure } from './api-failure';

/** Auth endpoints answer 401 as part of normal flow; they must not trigger the expiry redirect. */
const AUTH_ENDPOINT = /\/(login|login\/oauth2\/auth|logout|session)$/;

/** Adds credentials, normalises errors to ApiFailure and sends expired sessions to /login. */
export const apiInterceptor: HttpInterceptorFn = (req, next) => {
  const router = inject(Router);
  const redirect = inject(RedirectPath);
  const session = inject(SessionStore);

  return next(req.clone({ withCredentials: true })).pipe(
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
