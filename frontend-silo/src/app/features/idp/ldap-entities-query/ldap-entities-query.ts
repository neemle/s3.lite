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
  inject,
  signal,
} from '@angular/core';
import { DatePipe } from '@angular/common';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatOption, MatSelect } from '@angular/material/select';
import { LdapEntities } from '../../../api/models/ldap-entities';
import { IdpService } from '../../../api/services/idp.service';
import { PolicyService } from '../../../api/services/policy.service';
import { NotificationService } from '../../../core/layout/notification.service';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { hasAnyResult, toEntitiesRequest } from '../data/ldap-query';
import { LdapNameList } from '../ldap-name-list/ldap-name-list';
import { LdapResultsBlock } from '../ldap-results-block/ldap-results-block';

/** Looks up the policy mappings of LDAP users, groups and policies. */
@Component({
  selector: 'app-ldap-entities-query',
  imports: [
    DatePipe,
    LdapNameList,
    LdapResultsBlock,
    LoadingState,
    MatButton,
    MatFormField,
    MatHint,
    MatIcon,
    MatLabel,
    MatOption,
    MatSelect,
  ],
  templateUrl: './ldap-entities-query.html',
  styleUrl: './ldap-entities-query.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapEntitiesQuery implements OnInit {
  private readonly idp = inject(IdpService);
  private readonly policyApi = inject(PolicyService);
  private readonly notification = inject(NotificationService);

  protected readonly users = signal<readonly string[]>(['']);
  protected readonly groups = signal<readonly string[]>(['']);
  protected readonly policies = signal<readonly string[]>([]);
  protected readonly knownPolicies = signal<readonly string[]>([]);
  protected readonly policiesUnavailable = signal(false);
  protected readonly results = signal<LdapEntities | null>(null);
  protected readonly loading = signal(false);

  ngOnInit(): void {
    void this.loadPolicies();
  }

  protected has(results: LdapEntities): boolean {
    return hasAnyResult(results);
  }

  protected selectPolicies(names: string[]): void {
    this.policies.set(names);
  }

  protected async search(): Promise<void> {
    this.loading.set(true);
    try {
      const body = toEntitiesRequest(
        this.users(),
        this.groups(),
        this.policies(),
      );
      this.results.set(await this.idp.getLdapEntities({ body }));
    } catch (failure) {
      this.notification.error(failure);
    } finally {
      this.loading.set(false);
    }
  }

  private async loadPolicies(): Promise<void> {
    try {
      const res = await this.policyApi.listPolicies();
      const names = (res.policies ?? []).map((policy) => policy.name ?? '');
      this.knownPolicies.set(names.filter((name) => name !== ''));
    } catch {
      this.policiesUnavailable.set(true);
    }
  }
}
