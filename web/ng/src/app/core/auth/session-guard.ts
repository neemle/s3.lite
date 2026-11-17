import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { RedirectPath } from './redirect-path';
import { SessionStore } from './session-store';

/** Protects the shell: requires a valid session, otherwise remembers the target and goes to /login. */
export const sessionGuard: CanActivateFn = async (_route, state) => {
  const session = inject(SessionStore);
  const redirect = inject(RedirectPath);
  const router = inject(Router);
  if (await session.load()) {
    return true;
  }
  redirect.remember(state.url);
  return router.createUrlTree(['/login']);
};
