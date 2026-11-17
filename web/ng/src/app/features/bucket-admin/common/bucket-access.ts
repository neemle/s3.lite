import { Signal, computed, inject } from '@angular/core';
import { PermissionService } from '../../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../../core/permissions/scopes';
import { ScopeSpec } from './bucket-scopes';

/** Reactive permission check on the bucket resource. */
export function bucketCan(
  bucket: Signal<string>,
  spec: ScopeSpec,
): Signal<boolean> {
  const permissions = inject(PermissionService);
  return computed(() =>
    permissions.has(bucket(), spec.scopes, { matchAll: spec.matchAll }),
  );
}

/** Reactive permission check on the console UI resource (links to other pages). */
export function consoleCan(spec: ScopeSpec): Signal<boolean> {
  const permissions = inject(PermissionService);
  return computed(() =>
    permissions.has(CONSOLE_UI_RESOURCE, spec.scopes, {
      matchAll: spec.matchAll,
    }),
  );
}
