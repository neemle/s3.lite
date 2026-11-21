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
import { Bucket } from '../../../api/models/bucket';
import { BucketSettings } from '../state/bucket-detail-store';

export interface Row {
  readonly label: string;
  readonly value: string;
}

/** "Enabled", "Suspended" or "Unversioned". */
export function versioningLabel(
  info: Bucket | null,
  settings: BucketSettings,
): string {
  const status = settings.versioning?.status;
  if (status) {
    return status;
  }
  return info?.details?.versioning ? 'Enabled' : 'Unversioned';
}

export function lockingLabel(
  info: Bucket | null,
  settings: BucketSettings,
): string {
  const locked = settings.locking ?? info?.details?.locking;
  return locked ? 'Enabled' : 'Disabled';
}

/** "Governance, 30 days" or "Not configured". */
export function retentionLabel(settings: BucketSettings): string {
  const retention = settings.retention;
  if (!retention?.mode || !retention.validity) {
    return 'Not configured';
  }
  const mode = retention.mode.charAt(0).toUpperCase() + retention.mode.slice(1);
  return `${mode}, ${retention.validity} ${retention.unit ?? 'days'}`;
}

export function encryptionLabel(settings: BucketSettings): string {
  const algorithm = settings.encryption?.algorithm;
  if (!algorithm) {
    return 'Disabled';
  }
  const key = settings.encryption?.kmsMasterKeyID;
  return key ? `${algorithm} (key ${key})` : algorithm;
}

export function excludedPrefixes(settings: BucketSettings): string[] {
  const prefixes = settings.versioning?.excludedPrefixes ?? [];
  return prefixes.map((p) => p.prefix ?? '').filter((p) => p !== '');
}

export function tagEntries(info: Bucket | null): [string, string][] {
  return Object.entries(info?.details?.tags ?? {});
}

/** Plain-language summary of what an anonymous (not signed in) visitor can do. */
export function anonymousSummary(access: Bucket['access']): string {
  switch (access) {
    case 'PUBLIC':
      return 'Anyone can read objects in this bucket without signing in.';
    case 'CUSTOM':
      return 'A custom bucket policy applies. Review the policy document below.';
    case 'PRIVATE':
      return 'Anonymous access is off. Only authorised users can reach this bucket.';
    default:
      return 'The access policy is not available.';
  }
}

/** Pretty-prints a policy document; falls back to the raw text when it is not JSON. */
export function prettyPolicy(definition: string | undefined): string {
  if (!definition) {
    return '';
  }
  try {
    return JSON.stringify(JSON.parse(definition), null, 2);
  } catch {
    return definition;
  }
}
