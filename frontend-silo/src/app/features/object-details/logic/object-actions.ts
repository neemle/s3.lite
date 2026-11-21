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
import { BucketObject } from '../../../api/models/bucket-object';
import { BucketContext, PreviewKind } from '../object-details.types';
import { hasRealVersion } from './format';
import { ObjectCapabilities } from './object-capabilities';

export type ActionId =
  | 'download'
  | 'preview'
  | 'share'
  | 'tags'
  | 'legalHold'
  | 'retention'
  | 'versions'
  | 'delete';

export interface ActionItem {
  readonly id: ActionId;
  readonly label: string;
  readonly icon: string;
  readonly disabled: boolean;
  /** Why the action is unavailable (empty when enabled). */
  readonly hint: string;
  readonly danger: boolean;
}

export interface ActionInputs {
  readonly caps: ObjectCapabilities;
  readonly object: BucketObject;
  readonly context: BucketContext;
  readonly kind: PreviewKind;
  /** A specific (non-latest-by-default) version is selected in the route. */
  readonly versionSpecific: boolean;
  readonly versionsShown: boolean;
}

type Reason = readonly [applies: boolean, text: string];

function action(
  id: ActionId,
  label: string,
  icon: string,
  reasons: readonly Reason[],
): ActionItem {
  const blocked = reasons.find(([applies]) => applies);
  return {
    id,
    label,
    icon,
    disabled: !!blocked,
    hint: blocked?.[1] ?? '',
    danger: id === 'delete',
  };
}

const DENIED = (what: string): string => `You are not allowed to ${what}.`;
const MARKER = 'This version is a delete marker.';
const VERSION_ONLY = 'Not available while a specific version is selected.';
const LOCKING = 'Object locking is not enabled on this bucket.';

function markerOf(input: ActionInputs): Reason {
  return [!!input.object.is_delete_marker, MARKER];
}

function contentActions(input: ActionInputs): ActionItem[] {
  const { caps, kind } = input;
  const marker = markerOf(input);
  return [
    action('download', 'Download', 'download', [
      marker,
      [!caps.get, DENIED('download this object')],
    ]),
    action('preview', 'Preview', 'visibility', [
      marker,
      [!caps.get, DENIED('preview this object')],
      [kind === 'none', 'This file type cannot be previewed.'],
    ]),
    action('share', 'Share', 'share', [
      marker,
      [!caps.get, DENIED('share this object')],
    ]),
  ];
}

function protectionActions(input: ActionInputs): ActionItem[] {
  const { caps, context, versionSpecific } = input;
  const base: Reason[] = [markerOf(input), [versionSpecific, VERSION_ONLY]];
  const locking: Reason = [!context.lockingEnabled, LOCKING];
  return [
    action('tags', 'Tags', 'sell', [
      ...base,
      [!caps.setTags, DENIED('change tags')],
    ]),
    action('legalHold', 'Legal hold', 'gavel', [
      ...base,
      locking,
      [!caps.setLegalHold, DENIED('change the legal hold')],
    ]),
    action('retention', 'Retention', 'schedule', [
      ...base,
      locking,
      [!caps.setRetention, DENIED('change the retention')],
    ]),
  ];
}

function lifecycleActions(input: ActionInputs): ActionItem[] {
  const { caps, object, versionSpecific, versionsShown } = input;
  return [
    action(
      'versions',
      versionsShown ? 'Hide versions' : 'Show versions',
      'history',
      [
        [!hasRealVersion(object.version_id), 'This object has no versions.'],
        [!caps.listVersions, DENIED('list versions')],
      ],
    ),
    action('delete', versionSpecific ? 'Delete version' : 'Delete', 'delete', [
      [!caps.delete, DENIED('delete this object')],
      [!versionSpecific && !!object.is_delete_marker, MARKER],
    ]),
  ];
}

/** The object-level actions, each disabled with a reason when permissions or object state forbid it. */
export function buildActions(input: ActionInputs): ActionItem[] {
  return [
    ...contentActions(input),
    ...protectionActions(input),
    ...lifecycleActions(input),
  ];
}
