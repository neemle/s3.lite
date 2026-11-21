// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { HttpMethod, Route } from './console-call';
import { RouteTable } from './route-table';

function route(operation: string, method: HttpMethod, pattern: string): Route {
  return { operation, method, pattern, handler: () => Promise.resolve(operation) };
}

describe('RouteTable', () => {
  const table = new RouteTable([
    route('BucketInfo', 'GET', '/buckets/{name}'),
    route('ListBuckets', 'GET', '/buckets'),
    route('MakeBucket', 'POST', '/buckets'),
    route('Quota', 'GET', '/buckets/{bucket_name}/quota'),
    route('Special', 'GET', '/buckets/special'),
  ]);

  it('finds a route by method and path and reads the variables, decoded', () => {
    const match = table.find('get', '/buckets/my%20bucket');
    expect(match?.route.operation).toBe('BucketInfo');
    expect(match?.params).toEqual({ name: 'my bucket' });
    expect(table.find('GET', '/buckets/a/quota')?.params).toEqual({ bucket_name: 'a' });
  });

  it('prefers the route with more literal segments', () => {
    expect(table.find('GET', '/buckets/special')?.route.operation).toBe('Special');
  });

  it('tells the methods apart and ignores a trailing slash', () => {
    expect(table.find('POST', '/buckets/')?.route.operation).toBe('MakeBucket');
    expect(table.find('DELETE', '/buckets')).toBeUndefined();
  });

  it('finds nothing for another length or another literal', () => {
    expect(table.find('GET', '/buckets/a/b/c')).toBeUndefined();
    expect(table.find('GET', '/users')).toBeUndefined();
    expect(table.find('GET', '/')).toBeUndefined();
  });

  it('lists the keys of its routes', () => {
    expect(table.keys().sort()).toEqual([
      'GET /buckets',
      'GET /buckets/special',
      'GET /buckets/{bucket_name}/quota',
      'GET /buckets/{name}',
      'POST /buckets',
    ]);
  });

  it('refuses two routes for one method and pattern', () => {
    expect(() => new RouteTable([route('A', 'GET', '/a'), route('B', 'GET', '/a')])).toThrow('two routes for GET /a');
  });
});
