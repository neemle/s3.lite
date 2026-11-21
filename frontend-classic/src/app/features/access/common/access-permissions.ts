// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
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

  /** The server lets every user make, list and delete the access keys of the user itself, whatever the policy says. */
  canCreateAccessKey(): boolean {
    return true;
  }

  canEditAccessKey(): boolean {
    return this.permissions.can(S.updateServiceAccount);
  }

  canDeleteAccessKey(): boolean {
    return true;
  }

  /** Every user may change its own password (the server checks only that no policy denies it); an external identity has none. */
  canChangePassword(): boolean {
    return !this.externalIdp();
  }

  /** The identity comes from an external provider: it has no local password. */
  externalIdp(): boolean {
    return (this.session.session()?.features ?? []).includes('external-idp');
  }
}
