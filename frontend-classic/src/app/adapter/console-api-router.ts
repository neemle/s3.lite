// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpRequest, HttpResponse } from '@angular/common/http';
import { Injectable, InjectionToken, inject } from '@angular/core';
import { Observable, catchError, defer, from, throwError } from 'rxjs';
import { ApiConfiguration } from '../api/api-configuration';
import { ConsoleCall, Route } from './console-call';
import { toErrorResponse } from './error-mapping';
import { CONSOLE_ROUTES } from './handlers/routes';
import { bodyFor } from './response-body';
import { RouteTable } from './route-table';
import { ServerClient } from './server-client';
import { ApiError } from './signing/signed-http';

/** The routes the router serves; tests replace them. */
export const CONSOLE_ROUTE_LIST = new InjectionToken<readonly Route[]>('console routes', {
  providedIn: 'root',
  factory: () => CONSOLE_ROUTES,
});

/**
 * The console backend of the generated client, in the browser: a request below the virtual API root is answered by the
 * handler of its route (admin REST calls and signed S3 calls) and never reaches the network as it is.
 */
@Injectable({ providedIn: 'root' })
export class ConsoleApiRouter {
  private readonly client = inject(ServerClient);
  private readonly configuration = inject(ApiConfiguration);
  private readonly table = new RouteTable(inject(CONSOLE_ROUTE_LIST));

  /** Does the request belong to the virtual API root? */
  serves(request: HttpRequest<unknown>): boolean {
    return this.relativePath(request) !== '';
  }

  answer(request: HttpRequest<unknown>): Observable<HttpResponse<unknown>> {
    return defer(() => from(this.run(request))).pipe(
      catchError((error: unknown) => throwError(() => toErrorResponse(error, request.url))),
    );
  }

  private async run(request: HttpRequest<unknown>): Promise<HttpResponse<unknown>> {
    const url = new URL(request.url, document.baseURI);
    const match = this.table.find(request.method, this.relativePath(request));
    if (!match) {
      throw new ApiError(404, `${request.method} ${url.pathname} is not an operation of the console`);
    }
    const value = await match.route.handler(this.callOf(request, match.params, url), this.client);
    return new HttpResponse({ status: 200, url: request.url, body: bodyFor(request.responseType, value) });
  }

  private callOf(request: HttpRequest<unknown>, params: Readonly<Record<string, string>>, url: URL): ConsoleCall {
    const query: Record<string, string[]> = {};
    for (const [name, value] of url.searchParams) {
      (query[name] ??= []).push(value);
    }
    for (const name of request.params.keys()) {
      (query[name] ??= []).push(...(request.params.getAll(name) as string[]));
    }
    return { params, query, body: request.body };
  }

  /** The path of the request below the virtual root, or an empty text for a request that is not ours. */
  private relativePath(request: HttpRequest<unknown>): string {
    const root = new URL(this.configuration.rootUrl, document.baseURI).pathname.replace(/\/$/, '');
    const path = new URL(request.url, document.baseURI).pathname;
    return path.startsWith(`${root}/`) ? path.slice(root.length) : '';
  }
}
