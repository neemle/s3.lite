import { inject } from '@angular/core';
import { CanMatchFn, Route } from '@angular/router';
import { SessionStore } from '../auth/session-store';
import { PermissionService } from './permission.service';
import { CONSOLE_UI_RESOURCE } from './scopes';

/** Route data read by permissionMatch: UI scopes of which at least one must be held. */
export interface PermissionRouteData {
  readonly scopes?: readonly string[];
}

/**
 * Route does not match (so the wildcard 404 route takes over) without the required UI scopes. Route
 * matching runs before the shell's session guard, so a cold page load (deep link, reload) has to wait
 * for the session here: its permissions are what is being checked.
 */
export const permissionMatch: CanMatchFn = async (route: Route) => {
  const scopes = (route.data as PermissionRouteData | undefined)?.scopes;
  if (!scopes?.length) {
    return true;
  }
  const session = inject(SessionStore);
  const permissions = inject(PermissionService);
  await session.load();
  return permissions.has(CONSOLE_UI_RESOURCE, scopes);
};
