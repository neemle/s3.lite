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
