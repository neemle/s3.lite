import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { SessionService } from './session.service';

/** Sends a visitor who is not signed in to the login page. */
export const authGuard: CanActivateFn = () => (inject(SessionService).signedIn() ? true : inject(Router).createUrlTree(['/login']));
