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
import { HttpErrorResponse } from '@angular/common/http';
import { ApiError } from '../../api/models/api-error';

/** Normalised failure thrown by every API call (see apiInterceptor). */
export class ApiFailure {
  constructor(
    readonly status: number,
    readonly message: string,
    readonly detail: string = '',
  ) {}
}

const UNREACHABLE = 'The backend cannot be reached.';

function parseBody(body: unknown): ApiError {
  if (typeof body !== 'string') {
    return (body ?? {}) as ApiError;
  }
  try {
    return JSON.parse(body) as ApiError;
  } catch {
    return { message: body };
  }
}

export function toApiFailure(error: unknown): ApiFailure {
  if (error instanceof ApiFailure) {
    return error;
  }
  if (error instanceof HttpErrorResponse) {
    const body = parseBody(error.error);
    const fallback = error.status === 0 ? UNREACHABLE : error.statusText;
    return new ApiFailure(
      error.status,
      body.message || fallback,
      body.detailedMessage,
    );
  }
  return new ApiFailure(
    0,
    error instanceof Error ? error.message : String(error),
  );
}
