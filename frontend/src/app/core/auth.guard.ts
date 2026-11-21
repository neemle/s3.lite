import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { AccessService } from './access.service';
import { SessionService } from './session.service';

/** Sends a visitor who is not signed in to the login page. */
export const authGuard: CanActivateFn = () => (inject(SessionService).signedIn() ? true : inject(Router).createUrlTree(['/login']));

/**
 * Lets only an administrator into the administration area; anyone else goes to the files area. The answer comes from the
 * server (see AccessService), asked once per sign in.
 */
export const adminGuard: CanActivateFn = async () => {
  // Everything that needs the injection context is taken before the first await.
  const access = inject(AccessService);
  const router = inject(Router);
  const isAdmin = access.isAdmin() ?? (await access.probe());
  return isAdmin ? true : router.createUrlTree(['/files']);
};
