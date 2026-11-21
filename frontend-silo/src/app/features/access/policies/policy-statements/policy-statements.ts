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
  signal,
} from '@angular/core';
import { SearchField } from '../../common/search-field/search-field';
import { filterStatements, parseStatements } from './statements';

/** Read-only summary of the statements of a policy document, with a search filter. */
@Component({
  selector: 'app-policy-statements',
  imports: [SearchField],
  templateUrl: './policy-statements.html',
  styleUrl: './policy-statements.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyStatements {
  readonly policy = input('');

  protected readonly term = signal('');
  private readonly statements = computed(() => parseStatements(this.policy()));
  protected readonly visible = computed(() =>
    filterStatements(this.statements(), this.term()),
  );
  protected readonly total = computed(() => this.statements().length);
  protected readonly emptyText = computed(() =>
    this.term()
      ? 'No statement matches the search.'
      : 'The policy has no statements.',
  );
}
