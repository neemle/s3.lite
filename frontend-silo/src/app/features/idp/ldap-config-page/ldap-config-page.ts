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
import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
} from '@angular/core';
import { MatProgressBar } from '@angular/material/progress-bar';
import { MatTab, MatTabContent, MatTabGroup } from '@angular/material/tabs';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import { LdapConfigStore } from '../data/ldap-config.store';
import { LdapConfigTab } from '../ldap-config-tab/ldap-config-tab';
import { LdapEntitiesQuery } from '../ldap-entities-query/ldap-entities-query';

/** `identity/ldap/configuration`: the LDAP identity provider and its entity lookups. */
@Component({
  selector: 'app-ldap-config-page',
  imports: [
    ErrorBanner,
    LdapConfigTab,
    LdapEntitiesQuery,
    LoadingState,
    MatProgressBar,
    MatTab,
    MatTabContent,
    MatTabGroup,
    PageHeader,
  ],
  providers: [LdapConfigStore],
  templateUrl: './ldap-config-page.html',
  styleUrl: './ldap-config-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapConfigPage implements OnInit {
  protected readonly store = inject(LdapConfigStore);
  private readonly permissions = inject(PermissionService);

  protected readonly canManage = computed(() =>
    this.permissions.can(SCOPES.adminConfigUpdate),
  );
  /** Entity lookups only make sense against an enabled, configured server. */
  protected readonly canQuery = computed(
    () => this.store.state().configured && this.store.state().enabled,
  );

  ngOnInit(): void {
    if (this.canManage()) {
      void this.store.load();
    }
  }
}
