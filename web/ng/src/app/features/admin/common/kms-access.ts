import { Signal, computed, inject } from '@angular/core';
import { PermissionService } from '../../../core/permissions/permission.service';
import { kmsScopes } from './admin-scopes';

/** Reactive check of a KMS action; `kms:*` always grants it. */
export function kmsCan(action: string): Signal<boolean> {
  const permissions = inject(PermissionService);
  return computed(() =>
    kmsScopes(action).some((scope) => permissions.can(scope)),
  );
}
