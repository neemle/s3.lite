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
import { KmsKeyInfo } from '../../../api/models/kms-key-info';
import { KmsService } from '../../../api/services/kms.service';
import { listState } from '../../../shared/list-state';

/** Server state of the KMS keys: list by pattern and create. */
@Injectable()
export class KmsKeysStore {
  private readonly kms = inject(KmsService);
  private readonly list = listState<KmsKeyInfo>();

  readonly keys = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;

  /** An empty pattern lists every key. */
  load(pattern: string): Promise<void> {
    const trimmed = pattern.trim();
    return this.list.load(async () => {
      const res = await this.kms.kmsListKeys({
        pattern: trimmed === '' ? '*' : trimmed,
      });
      return res.results ?? [];
    });
  }

  async create(name: string): Promise<void> {
    await this.kms.kmsCreateKey({ body: { key: name } });
  }
}
