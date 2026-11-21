// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import type { ServerClient } from './server-client';

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'DELETE' | 'PATCH';

/** What a handler is given: the parts of one request of the generated API client, already decoded. */
export interface ConsoleCall {
  /** The values of the `{name}` variables of the route pattern. */
  readonly params: Readonly<Record<string, string>>;
  /** The query parameters; a name can be repeated. */
  readonly query: Readonly<Record<string, readonly string[]>>;
  /** The JSON body (or the `FormData`) of the request, `null` when there is none. */
  readonly body: unknown;
}

/** Answers one operation of the generated client; whatever it returns is the body of the reply. */
export type Handler = (call: ConsoleCall, client: ServerClient) => Promise<unknown>;

/** One entry of the route table: an operation of the generated client and what answers it. */
export interface Route {
  /** The name of the operation in the generated client (for messages). */
  readonly operation: string;
  readonly method: HttpMethod;
  /** The path of the operation with `{name}` variables, as the generated client declares it. */
  readonly pattern: string;
  readonly handler: Handler;
}

/** The query parameters of a call, read by name as text or as a flag. */
export class QueryParams {
  constructor(private readonly query: ConsoleCall['query']) {}

  /** The first value of the parameter; empty when it is absent. */
  text(name: string): string {
    return this.query[name]?.[0] ?? '';
  }

  /** The value, or undefined when it is absent or empty. */
  optional(name: string): string | undefined {
    return this.text(name) || undefined;
  }

  /** Is the parameter `true`? */
  flag(name: string): boolean {
    return this.text(name) === 'true';
  }

  /** The id of a version; a bucket without versioning has the placeholder `null`, which means no version. */
  versionId(name = 'version_id'): string | undefined {
    const id = this.text(name);
    return id && id !== 'null' ? id : undefined;
  }
}
