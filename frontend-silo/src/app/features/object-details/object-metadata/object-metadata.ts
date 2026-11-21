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
  computed,
  input,
} from '@angular/core';
import { metadataText } from '../logic/format';
import { ObjectMetadata } from '../object-details.types';

interface MetadataEntry {
  readonly name: string;
  readonly value: string;
}

/** System headers and user metadata of the shown version (React: ObjectMetaData). */
@Component({
  selector: 'app-object-metadata',
  templateUrl: './object-metadata.html',
  styleUrl: './object-metadata.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectMetadataList {
  readonly metadata = input.required<ObjectMetadata>();
  readonly loading = input(false);

  protected readonly entries = computed<MetadataEntry[]>(() =>
    Object.entries(this.metadata())
      .map(([name, value]) => ({ name, value: metadataText(value) }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
}
