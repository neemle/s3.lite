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
import { PermissionService } from '../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE, SCOPES } from '../../core/permissions/scopes';

/** Scope groups of the identity screens (ported from the React console permission lists). */
export const IDENTITY_SCOPES = {
  listUsers: [SCOPES.adminListUsers],
  viewUser: ['admin:GetUser', SCOPES.adminListUsers],
  addToGroup: ['admin:AddUserToGroup'],
  deleteUser: ['admin:DeleteUser'],
  enableUser: ['admin:EnableUser'],
  disableUser: ['admin:DisableUser'],
  createUser: [
    'admin:CreateUser',
    SCOPES.adminListUserPolicies,
    SCOPES.adminListGroups,
    'admin:AttachUserOrGroupPolicy',
  ],
  assignPolicy: [
    'admin:AttachUserOrGroupPolicy',
    SCOPES.adminListUserPolicies,
    'admin:GetPolicy',
  ],
  assignGroup: [
    'admin:AddUserToGroup',
    'admin:RemoveUserFromGroup',
    SCOPES.adminListGroups,
    'admin:EnableUser',
  ],
  applyGroupPolicy: [
    'admin:AttachUserOrGroupPolicy',
    SCOPES.adminListUserPolicies,
  ],
  listGroups: [SCOPES.adminListGroups],
  getGroup: ['admin:GetGroup'],
  deleteGroup: ['admin:RemoveUserFromGroup'],
  createGroup: ['admin:AddUserToGroup', SCOPES.adminListUsers],
  editMembers: ['admin:AddUserToGroup', SCOPES.adminListUsers],
  toggleGroup: ['admin:EnableGroup', 'admin:DisableGroup'],
  viewPolicy: ['admin:GetPolicy'],
  listAccessKeys: [
    'admin:ListServiceAccounts',
    'admin:UpdateServiceAccount',
    'admin:RemoveServiceAccount',
  ],
  createAccessKey: [
    SCOPES.adminCreateServiceAccount,
    'admin:UpdateServiceAccount',
    'admin:RemoveServiceAccount',
    'admin:ListServiceAccounts',
  ],
} as const;

type ScopeList = readonly string[];

/** Permission questions of the identity screens, answered from the reactive session grants. */
@Injectable({ providedIn: 'root' })
export class IdentityPermissions {
  private readonly permissions = inject(PermissionService);

  readonly canListUsers = () => this.any(IDENTITY_SCOPES.listUsers);
  readonly canViewUser = () => this.any(IDENTITY_SCOPES.viewUser);
  readonly canAddToGroup = () => this.any(IDENTITY_SCOPES.addToGroup);
  readonly canDeleteUser = () => this.any(IDENTITY_SCOPES.deleteUser);
  readonly canEnableUser = () => this.any(IDENTITY_SCOPES.enableUser);
  readonly canDisableUser = () => this.any(IDENTITY_SCOPES.disableUser);
  readonly canCreateUser = () => this.all(IDENTITY_SCOPES.createUser);
  readonly canAssignPolicy = () => this.all(IDENTITY_SCOPES.assignPolicy);
  readonly canAssignGroup = () => this.all(IDENTITY_SCOPES.assignGroup);
  readonly canApplyGroupPolicy = () =>
    this.all(IDENTITY_SCOPES.applyGroupPolicy);
  readonly canListGroups = () => this.any(IDENTITY_SCOPES.listGroups);
  readonly canGetGroup = () => this.any(IDENTITY_SCOPES.getGroup);
  readonly canDeleteGroup = () => this.any(IDENTITY_SCOPES.deleteGroup);
  readonly canCreateGroup = () => this.all(IDENTITY_SCOPES.createGroup);
  readonly canEditMembers = () => this.all(IDENTITY_SCOPES.editMembers);
  readonly canToggleGroup = () => this.all(IDENTITY_SCOPES.toggleGroup);
  readonly canViewPolicy = () => this.all(IDENTITY_SCOPES.viewPolicy);
  readonly canListAccessKeys = () => this.any(IDENTITY_SCOPES.listAccessKeys);
  readonly canCreateAccessKey = () => this.all(IDENTITY_SCOPES.createAccessKey);

  /** Enabling or disabling a user takes the matching scope for the direction of the change. */
  canToggleUser(enabled: boolean): boolean {
    return enabled ? this.canDisableUser() : this.canEnableUser();
  }

  private any(scopes: ScopeList): boolean {
    return this.permissions.has(CONSOLE_UI_RESOURCE, scopes);
  }

  private all(scopes: ScopeList): boolean {
    return this.permissions.has(CONSOLE_UI_RESOURCE, scopes, {
      matchAll: true,
    });
  }
}
