// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { QueryParams } from './console-call';

describe('QueryParams', () => {
  const query = new QueryParams({ prefix: ['dir/', 'second'], empty: [''], recursive: ['true'], off: ['false'], version_id: ['v1'], null_id: ['null'], versionID: ['v2'] });

  it('reads the first value as text, empty when the parameter is absent', () => {
    expect(query.text('prefix')).toBe('dir/');
    expect(query.text('missing')).toBe('');
  });

  it('reads a value that is there, and nothing for an empty or absent one', () => {
    expect(query.optional('prefix')).toBe('dir/');
    expect(query.optional('empty')).toBeUndefined();
    expect(query.optional('missing')).toBeUndefined();
  });

  it('reads a flag', () => {
    expect(query.flag('recursive')).toBe(true);
    expect(query.flag('off')).toBe(false);
    expect(query.flag('missing')).toBe(false);
  });

  it('reads the id of a version under either name, and treats the placeholder of an unversioned bucket as no version', () => {
    expect(query.versionId()).toBe('v1');
    expect(query.versionId('versionID')).toBe('v2');
    expect(query.versionId('null_id')).toBeUndefined();
    expect(query.versionId('missing')).toBeUndefined();
  });
});
