// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { CONSOLE_ROUTES } from './handlers/routes';
import { RouteTable } from './route-table';

const FUNCTIONS_DIRECTORY = join('src', 'app', 'api', 'fn');
const EXPECTED_OPERATIONS = 121;

/** The method and path template of every operation of the generated API client (one file per operation). */
function generatedOperations(): { operation: string; key: string }[] {
  return readdirSync(FUNCTIONS_DIRECTORY, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .flatMap((directory) => readdirSync(join(FUNCTIONS_DIRECTORY, directory.name)).map((file) => join(directory.name, file)))
    .map((file) => {
      const text = readFileSync(join(FUNCTIONS_DIRECTORY, file), 'utf8');
      const name = /export function (\w+)\(/.exec(text)?.[1] ?? file;
      const method = new RegExp(String.raw`RequestBuilder[(]rootUrl, ${name}[.]PATH, '(\w+)'[)]`).exec(text)?.[1] ?? '';
      const pattern = new RegExp(String.raw`${name}[.]PATH = '([^']+)'`).exec(text)?.[1] ?? '';
      return { operation: name, key: RouteTable.keyOf(method, pattern) };
    });
}

describe('the route table against the generated API client', () => {
  const operations = generatedOperations();
  const keys = new Set(new RouteTable(CONSOLE_ROUTES).keys());

  it('reads all operations of the generated client', () => {
    expect(operations).toHaveLength(EXPECTED_OPERATIONS);
    expect(new Set(operations.map((entry) => entry.key)).size).toBe(EXPECTED_OPERATIONS);
  });

  it('has a handler or an explicit unsupported entry for every operation', () => {
    const missing = operations.filter((entry) => !keys.has(entry.key)).map((entry) => `${entry.operation}: ${entry.key}`);
    expect(missing).toEqual([]);
  });

  it('has no entry for an operation the generated client does not have', () => {
    const known = new Set(operations.map((entry) => entry.key));
    expect([...keys].filter((key) => !known.has(key))).toEqual([]);
  });
});
