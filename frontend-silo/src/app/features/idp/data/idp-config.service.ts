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
import { IdpServerConfiguration } from '../../../api/models/idp-server-configuration';
import { SetIdpResponse } from '../../../api/models/set-idp-response';
import { IdpService } from '../../../api/services/idp.service';
import { ServerRestart } from '../../../core/layout/server-restart';
import { OPENID_TYPE } from '../idp-paths';

/** OpenID identity-provider configurations (`/idp/openid`); writes flag a pending restart. */
@Injectable({ providedIn: 'root' })
export class IdpConfigService {
  private readonly idp = inject(IdpService);
  private readonly restart = inject(ServerRestart);

  async list(): Promise<IdpServerConfiguration[]> {
    const res = await this.idp.listConfigurations({ type: OPENID_TYPE });
    return res.results ?? [];
  }

  get(name: string): Promise<IdpServerConfiguration> {
    return this.idp.getConfiguration({ name, type: OPENID_TYPE });
  }

  async create(name: string, input: string): Promise<void> {
    const res = await this.idp.createConfiguration({
      type: OPENID_TYPE,
      body: { name, input },
    });
    this.flagRestart(res);
  }

  async update(name: string, input: string): Promise<void> {
    const res = await this.idp.updateConfiguration({
      name,
      type: OPENID_TYPE,
      body: { input },
    });
    this.flagRestart(res);
  }

  async remove(name: string): Promise<void> {
    const res = await this.idp.deleteConfiguration({ name, type: OPENID_TYPE });
    this.flagRestart(res);
  }

  private flagRestart(res: SetIdpResponse): void {
    if (res.restart) {
      this.restart.markNeeded();
    }
  }
}
