import { Injectable, inject } from '@angular/core';
import { SessionStore } from '../auth/session-store';
import { MatchOptions, hasPermission } from './grants';
import { CONSOLE_UI_RESOURCE } from './scopes';

/** Reads the session permission map. Call inside computed()/templates to stay reactive. */
@Injectable({ providedIn: 'root' })
export class PermissionService {
  private readonly session = inject(SessionStore);

  /** Does the user hold the scopes (any, or all with matchAll) on the resource? */
  has(
    resource: string | readonly string[] | undefined,
    scopes: readonly string[],
    options?: MatchOptions,
  ): boolean {
    return hasPermission(this.session.permissions(), resource, scopes, options);
  }

  /** Single action on a resource; the resource defaults to the console UI key. */
  can(
    action: string,
    resource: string | readonly string[] = CONSOLE_UI_RESOURCE,
  ): boolean {
    return this.has(resource, [action]);
  }
}
