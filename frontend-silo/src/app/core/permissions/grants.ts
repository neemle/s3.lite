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
import { S3_ALL_RESOURCES, SCOPES } from './scopes';

/** Session permissions: resource (ARN or UI key) -> allowed actions. */
export type Grants = Readonly<Record<string, readonly string[]>>;

export interface MatchOptions {
  /** Require every scope instead of any one of them. */
  readonly matchAll?: boolean;
  /** Also accept grants on resources that merely contain the given name. */
  readonly containsResource?: boolean;
}

const S3_PREFIX = 'arn:aws:s3:::';

function wildcardMatches(key: string, path: string): boolean {
  const section = key.split(':').slice(-1)[0] ?? '';
  const pattern = section.replace('/', '\\/').replace('*', '($|\\/?(.*?))');
  try {
    return new RegExp(pattern).test(path);
  } catch {
    return false;
  }
}

function resourceGrants(grants: Grants, name: string): string[] {
  const wildcards = Object.keys(grants).filter(
    (k) => k.includes('*') && k !== S3_ALL_RESOURCES,
  );
  return [
    grants[name],
    grants[`${S3_PREFIX}${name}/*`],
    grants[`${S3_PREFIX}${name}/`],
    grants[`${S3_PREFIX}${name}`],
    ...wildcards.filter((k) => wildcardMatches(k, name)).map((k) => grants[k]),
  ].flatMap((list) => list ?? []);
}

function containedGrants(grants: Grants, name: string): string[] {
  return Object.entries(grants)
    .filter(([key]) => key.includes(`${S3_PREFIX}${name}`))
    .flatMap(([, actions]) => actions);
}

function anyResourceGrants(
  grants: Grants,
  scopes: readonly string[],
): string[] {
  const all = Object.values(grants).flat();
  return scopes.filter((scope) =>
    all.some((a) => a === scope || a === SCOPES.s3All),
  );
}

function satisfies(
  held: readonly string[],
  required: readonly string[],
  matchAll: boolean,
) {
  const s3All = held.includes(SCOPES.s3All);
  const adminAll = held.includes(SCOPES.adminAll);
  const ok = required.filter(
    (scope) =>
      held.includes(scope) ||
      (scope.includes('s3:') && s3All) ||
      (scope.includes('admin:') && adminAll),
  );
  return matchAll ? ok.length === required.length : ok.length > 0;
}

/** Port of the React console's hasPermission(resource, scopes, matchAll, containsResource). */
export function hasPermission(
  grants: Grants,
  resource: string | readonly string[] | undefined,
  scopes: readonly string[],
  options: MatchOptions = {},
): boolean {
  if (!resource || resource.length === 0) {
    return false;
  }
  const names = typeof resource === 'string' ? [resource] : resource;
  const held = [
    ...names.flatMap((name) => resourceGrants(grants, name)),
    ...(options.containsResource
      ? names.flatMap((n) => containedGrants(grants, n))
      : []),
    ...(grants[S3_ALL_RESOURCES] ?? []),
    ...(resource === '*' ? anyResourceGrants(grants, scopes) : []),
  ];
  return satisfies(held, scopes, options.matchAll ?? false);
}
