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
import { Configuration } from '../../../api/models/configuration';
import { ConfigurationKv } from '../../../api/models/configuration-kv';
import { ConfigurationService } from '../../../api/services/configuration.service';
import { ServerRestart } from '../../../core/layout/server-restart';
import { IGNORED_SUBSYSTEMS } from './subsystems';

/** Config key/value calls; flags the shell restart banner when a change needs a restart. */
@Injectable({ providedIn: 'root' })
export class SettingsApi {
  private readonly configs = inject(ConfigurationService);
  private readonly restart = inject(ServerRestart);

  /** Subsystem names the server offers (without the ones this console ignores). */
  async listSubsystems(): Promise<string[]> {
    const res = await this.configs.listConfig();
    return (res.configurations ?? [])
      .map((config) => config.key ?? '')
      .filter((key) => key !== '' && !IGNORED_SUBSYSTEMS.includes(key));
  }

  info(name: string): Promise<Configuration[]> {
    return this.configs.configInfo({ name });
  }

  /** Saves key/values; resolves to whether the server needs a restart to apply them. */
  async save(
    name: string,
    keyValues: readonly ConfigurationKv[],
    arnResourceId?: string,
  ): Promise<boolean> {
    const res = await this.configs.setConfig({
      name,
      body: { key_values: [...keyValues], arn_resource_id: arnResourceId },
    });
    const restart = res.restart === true;
    if (restart) {
      this.restart.markNeeded();
    }
    return restart;
  }

  /** Restores the defaults of a subsystem (or deletes a named webhook target). */
  async reset(name: string): Promise<void> {
    await this.configs.resetConfig({ name });
    this.restart.markNeeded();
  }
}
