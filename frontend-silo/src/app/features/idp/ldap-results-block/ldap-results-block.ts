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
import { LdapEntities } from '../../../api/models/ldap-entities';
import { LdapEntityKind, resultEntries } from '../data/ldap-query';

/** The mappings found for one entity family (groups, users or policies). */
@Component({
  selector: 'app-ldap-results-block',
  templateUrl: './ldap-results-block.html',
  styleUrl: './ldap-results-block.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LdapResultsBlock {
  readonly kind = input.required<LdapEntityKind>();
  readonly results = input.required<LdapEntities>();

  protected readonly entries = computed(() =>
    resultEntries(this.kind(), this.results()),
  );
}
