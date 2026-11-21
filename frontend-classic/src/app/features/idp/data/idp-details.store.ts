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
import { Injectable, computed, inject, signal } from '@angular/core';
import { IdpServerConfiguration } from '../../../api/models/idp-server-configuration';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import { IdpConfigService } from './idp-config.service';
import { parseIdpInfo } from './idp-info';

/** Server state of one OpenID configuration (one instance per details page). */
@Injectable()
export class IdpDetailsStore {
  private readonly api = inject(IdpConfigService);
  private readonly nameState = signal('');
  private readonly configState = signal<IdpServerConfiguration | null>(null);
  private readonly loadingState = signal(false);
  private readonly errorState = signal<ApiFailure | null>(null);

  readonly name = this.nameState.asReadonly();
  readonly config = this.configState.asReadonly();
  readonly loading = this.loadingState.asReadonly();
  readonly error = this.errorState.asReadonly();
  readonly parsed = computed(() =>
    parseIdpInfo(this.configState()?.info ?? [], this.nameState()),
  );
  /** Any key set from the environment makes the whole configuration read-only here. */
  readonly envOverride = computed(
    () => Object.keys(this.parsed().overrides).length > 0,
  );

  async load(name: string): Promise<void> {
    this.nameState.set(name);
    this.loadingState.set(true);
    this.errorState.set(null);
    try {
      this.configState.set(await this.api.get(name));
    } catch (failure) {
      this.errorState.set(toApiFailure(failure));
    } finally {
      this.loadingState.set(false);
    }
  }

  async save(input: string): Promise<void> {
    await this.api.update(this.nameState(), input);
    await this.load(this.nameState());
  }

  async setEnabled(enabled: boolean): Promise<void> {
    await this.api.update(this.nameState(), `enable=${enabled ? 'on' : 'off'}`);
    await this.load(this.nameState());
  }

  remove(): Promise<void> {
    return this.api.remove(this.nameState());
  }
}
