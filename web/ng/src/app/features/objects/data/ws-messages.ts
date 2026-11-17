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
