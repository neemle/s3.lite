// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import initiate from '../fixtures/s3/multipart-initiate.json';
import { MultipartXml } from './multipart-xml';

describe('MultipartXml', () => {
  it('reads the upload id of the recorded answer', () => {
    expect(MultipartXml.parseUploadId(initiate.body)).toMatch(/^[A-Za-z0-9+/=]{40,}$/);
  });

  it('builds the completion with the parts in the order of their numbers and the etags as the server sent them', () => {
    expect(
      MultipartXml.buildComplete([
        { number: 2, etag: '"b"' },
        { number: 1, etag: '"a"' },
      ]),
    ).toBe(
      '<CompleteMultipartUpload xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Part><PartNumber>1</PartNumber><ETag>&quot;a&quot;</ETag></Part><Part><PartNumber>2</PartNumber><ETag>&quot;b&quot;</ETag></Part></CompleteMultipartUpload>',
    );
  });
});
