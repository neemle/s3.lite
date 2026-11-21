// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { HttpMethod, Route } from './console-call';

export interface RouteMatch {
  readonly route: Route;
  readonly params: Readonly<Record<string, string>>;
}

interface CompiledRoute {
  readonly route: Route;
  readonly segments: readonly string[];
  readonly literalCount: number;
}

const VARIABLE = /^\{(.+)\}$/;

function segmentsOf(path: string): string[] {
  return path.split('/').filter((segment) => segment !== '');
}

/** The operations of the generated client by method and path pattern; a path of a request finds its route here. */
export class RouteTable {
  private readonly compiled: readonly CompiledRoute[];

  constructor(routes: readonly Route[]) {
    const seen = new Set<string>();
    for (const route of routes) {
      const key = RouteTable.keyOf(route.method, route.pattern);
      if (seen.has(key)) {
        throw new Error(`two routes for ${key}`);
      }
      seen.add(key);
    }
    this.compiled = routes
      .map((route) => {
        const segments = segmentsOf(route.pattern);
        return { route, segments, literalCount: segments.filter((segment) => !VARIABLE.test(segment)).length };
      })
      .sort((first, second) => second.literalCount - first.literalCount);
  }

  static keyOf(method: HttpMethod | string, pattern: string): string {
    return `${method.toUpperCase()} ${pattern}`;
  }

  /** The keys (`GET /buckets/{name}`) of all routes. */
  keys(): string[] {
    return this.compiled.map((entry) => RouteTable.keyOf(entry.route.method, entry.route.pattern));
  }

  /** The route that serves a request path (variables still percent-encoded), the more literal one first. */
  find(method: string, path: string): RouteMatch | undefined {
    const wanted = segmentsOf(path);
    for (const entry of this.compiled) {
      const params = this.match(entry, method.toUpperCase(), wanted);
      if (params) {
        return { route: entry.route, params };
      }
    }
    return undefined;
  }

  private match(entry: CompiledRoute, method: string, wanted: readonly string[]): Record<string, string> | undefined {
    if (entry.route.method !== method || entry.segments.length !== wanted.length) {
      return undefined;
    }
    const params: Record<string, string> = {};
    for (const [index, segment] of entry.segments.entries()) {
      const name = VARIABLE.exec(segment)?.[1];
      if (name) {
        params[name] = decodeURIComponent(wanted[index] as string);
      } else if (segment !== wanted[index]) {
        return undefined;
      }
    }
    return params;
  }
}
