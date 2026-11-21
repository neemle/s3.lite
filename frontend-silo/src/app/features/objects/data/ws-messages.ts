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
/** Wire protocol of `/ws/objectManager` (ported from the React ListObjects types). */

export type ObjectManagerMode = 'objects' | 'rewind' | 'close' | 'cancel';

export interface ObjectManagerRequest {
  readonly mode: ObjectManagerMode;
  readonly request_id: number;
  readonly bucket_name?: string;
  readonly prefix?: string;
  /** ISO date, rewind mode only. */
  readonly date?: string;
}

export interface ObjectManagerItem {
  readonly name: string;
  readonly last_modified: string;
  readonly size: number;
  readonly version_id: string;
  readonly delete_flag: boolean;
  readonly is_latest: boolean;
}

export interface ObjectManagerErrorBody {
  readonly Code: number;
  readonly APIError: {
    readonly message?: string;
    readonly detailedMessage?: string;
  };
}

export interface ObjectManagerResponse {
  readonly request_id: number;
  readonly data?: readonly ObjectManagerItem[];
  readonly request_end?: boolean;
  readonly error?: ObjectManagerErrorBody;
  readonly prefix?: string;
  readonly bucketName?: string;
}

/** Raised on the stream when the server answers a request with an error. */
export class ObjectManagerError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly detail: string,
  ) {
    super(message);
  }
}

/** What a list stream emits: a (re)start marker, then chunks of items. */
export type ObjectManagerEvent =
  | { readonly kind: 'reset' }
  | { readonly kind: 'items'; readonly items: readonly ObjectManagerItem[] };
