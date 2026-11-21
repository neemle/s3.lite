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
import { Injectable, inject, signal } from '@angular/core';
import { ConfigurationService } from '../../../api/services/configuration.service';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import { ServerRestart } from '../../../core/layout/server-restart';
import { IdpValues } from './idp-fields';
import {
  EMPTY_LDAP_CONFIG,
  LDAP_SUBSYSTEM,
  parseLdapConfig,
  toKeyValues,
} from './ldap-config';

/** Server state of the LDAP identity provider (one instance per LDAP page). */
@Injectable()
export class LdapConfigStore {
  private readonly configs = inject(ConfigurationService);
  private readonly restart = inject(ServerRestart);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<ApiFailure | null>(null);
  private readonly stateValue = signal(EMPTY_LDAP_CONFIG);
  private readonly loadedState = signal(false);

  readonly state = this.stateValue.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  /** True once a load succeeded; later reloads keep showing the previous state. */
  readonly loaded = this.loadedState.asReadonly();

  async load(): Promise<void> {
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      const res = await this.configs.configInfo({ name: LDAP_SUBSYSTEM });
      this.stateValue.set(parseLdapConfig(res[0]?.key_values ?? []));
      this.loadedState.set(true);
    } catch (failure) {
      this.errorState.set(toApiFailure(failure));
    } finally {
      this.loadingState.set(false);
    }
  }

  async save(values: IdpValues): Promise<void> {
    const res = await this.configs.setConfig({
      name: LDAP_SUBSYSTEM,
      body: { key_values: toKeyValues(values) },
    });
    this.afterWrite(res.restart);
    await this.load();
  }

  async setEnabled(enabled: boolean): Promise<void> {
    const res = await this.configs.setConfig({
      name: LDAP_SUBSYSTEM,
      body: { key_values: [{ key: 'enable', value: enabled ? 'on' : 'off' }] },
    });
    this.afterWrite(res.restart);
    await this.load();
  }

  async reset(): Promise<void> {
    await this.configs.resetConfig({ name: LDAP_SUBSYSTEM });
    this.restart.markNeeded();
    await this.load();
  }

  private afterWrite(restart: boolean | undefined): void {
    if (restart) {
      this.restart.markNeeded();
    }
  }
}
