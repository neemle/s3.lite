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
  input,
  model,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import {
  MatFormField,
  MatLabel,
  MatSuffix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';

/** A growing list of free-text names (one input per entry, the last row adds another). */
@Component({
  selector: 'app-ldap-name-list',
  imports: [
    MatFormField,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    MatSuffix,
  ],
  templateUrl: './ldap-name-list.html',
  styleUrl: './ldap-name-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapNameList {
  readonly label = input.required<string>();
  readonly names = model.required<readonly string[]>();

  protected edit(index: number, event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.names.update((all) =>
      all.map((old, i) => (i === index ? value : old)),
    );
  }

  protected add(): void {
    this.names.update((all) => [...all, '']);
  }

  protected remove(index: number): void {
    this.names.update((all) => all.filter((_, i) => i !== index));
  }
}
