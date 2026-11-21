// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import deleteOk from '../fixtures/s3/delete-ok.json';
import deleteRefused from '../fixtures/s3/delete-refused.json';
import { DeleteObjectsXml } from './delete-objects-xml';

describe('DeleteObjectsXml', () => {
  it('builds a quiet request with the keys, the versions and the escaped names', () => {
    expect(DeleteObjectsXml.build([{ key: 'a&b.txt' }, { key: 'c', versionId: 'v1' }])).toBe(
      '<Delete xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Quiet>true</Quiet><Object><Key>a&amp;b.txt</Key></Object><Object><Key>c</Key><VersionId>v1</VersionId></Object></Delete>',
    );
  });

  it('reads the objects the server refused (recorded answer) and none when all went', () => {
    expect(DeleteObjectsXml.parseFailures(deleteRefused.body)).toEqual([
      { key: 'lock.txt', versionId: expect.stringMatching(/^[0-9a-f-]{36}$/), code: 'InvalidRequest', message: 'Object is WORM protected and cannot be overwritten' },
    ]);
    expect(DeleteObjectsXml.parseFailures(deleteOk.body)).toEqual([]);
  });
});
