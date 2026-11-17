import { Injectable, inject } from '@angular/core';
import { SessionStore } from '../../../core/auth/session-store';
import { PermissionService } from '../../../core/permissions/permission.service';
import { ACCESS_SCOPES as S } from './access-scopes';

/** Permission questions of the policy, access key and account screens (reactive session grants). */
@Injectable({ providedIn: 'root' })
export class AccessPermissions {
  private readonly permissions = inject(PermissionService);
  private readonly session = inject(SessionStore);

  canListPolicies(): boolean {
    return this.permissions.can(S.listPolicies);
  }

  canViewPolicy(): boolean {
    return this.permissions.can(S.getPolicy);
  }

  canCreatePolicy(): boolean {
    return this.permissions.can(S.createPolicy);
  }

  canDeletePolicy(): boolean {
    return this.permissions.can(S.deletePolicy);
  }

  canListUsers(): boolean {
    return this.permissions.can(S.listUsers);
  }

  canViewUser(): boolean {
    return this.canListUsers() && this.permissions.can(S.getUser);
  }

  canListGroups(): boolean {
    return this.permissions.can(S.listGroups);
  }

  canViewGroup(): boolean {
    return this.canListGroups() && this.permissions.can(S.getGroup);
  }

  canCreateAccessKey(): boolean {
    return this.permissions.can(S.createServiceAccount);
  }

  canEditAccessKey(): boolean {
    return this.permissions.can(S.updateServiceAccount);
  }

  canDeleteAccessKey(): boolean {
    return this.permissions.can(S.removeServiceAccount);
  }

  /** Own password change needs the user-management grant and a locally managed identity. */
  canChangePassword(): boolean {
    return this.permissions.can(S.createUser) && !this.externalIdp();
  }

  /** The identity comes from an external provider: it has no local password. */
  externalIdp(): boolean {
    return (this.session.session()?.features ?? []).includes('external-idp');
  }
}
