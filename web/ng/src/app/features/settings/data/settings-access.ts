import { Signal, computed, inject } from '@angular/core';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';

/** Reactive check of the permission to change the server configuration. */
export function injectCanConfigure(): Signal<boolean> {
  const permissions = inject(PermissionService);
  return computed(() => permissions.can(SCOPES.adminConfigUpdate));
}
