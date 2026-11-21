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
import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { firstValueFrom } from 'rxjs';
import { ApiConfiguration } from '../../../api/api-configuration';
import { ConfigurationService } from '../../../api/services/configuration.service';
import { ServerRestart } from '../../../core/layout/server-restart';
import { saveBlob } from '../../../shared/file-save';

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/** `MM-dd-yyyy-HH-mm-ss`, the stamp the React console puts in the export file name. */
export function exportStamp(now: Date): string {
  const date = [now.getMonth() + 1, now.getDate(), now.getFullYear()];
  const time = [now.getHours(), now.getMinutes(), now.getSeconds()];
  return [...date, ...time].map((part) => pad(part)).join('-');
}

function decodeBase64(value: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(value), (char) => char.charCodeAt(0));
}

/**
 * Whole-server config export and import. Export uses the generated `ExportConfig` call (base64
 * payload, saved as a file). Import is `POST /configs/import`, which has no operationId in
 * swagger.yml, so this wraps HttpClient to send the file under its own name.
 */
@Injectable({ providedIn: 'root' })
export class ConfigTransferService {
  private readonly configs = inject(ConfigurationService);
  private readonly http = inject(HttpClient);
  private readonly api = inject(ApiConfiguration);
  private readonly restart = inject(ServerRestart);

  async exportToFile(): Promise<void> {
    const res = await this.configs.exportConfig();
    const blob = new Blob([decodeBase64(res.value ?? '')]);
    saveBlob(blob, `s3lite-server-config-${exportStamp(new Date())}.conf`);
  }

  /** Uploads the config file; the server then needs a restart to apply it. */
  async importFile(file: File): Promise<void> {
    const body = new FormData();
    body.append('file', file, file.name);
    await firstValueFrom(
      this.http.post(`${this.api.rootUrl}/configs/import`, body, {
        responseType: 'text',
      }),
    );
    this.restart.markNeeded();
  }
}
