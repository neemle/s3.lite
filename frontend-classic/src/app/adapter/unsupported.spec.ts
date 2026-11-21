// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { unsupported } from './unsupported';

describe('unsupported', () => {
  const call = { params: {}, query: {}, body: null };

  it('answers 501 and names the operation', async () => {
    const route = unsupported('MakeBucket', 'POST', '/buckets');
    expect([route.operation, route.method, route.pattern]).toEqual(['MakeBucket', 'POST', '/buckets']);
    await expect(route.handler(call, undefined as never)).rejects.toMatchObject({
      status: 501,
      message: 'MakeBucket is not available in this console yet',
    });
  });

  it('gives the reason when there is one', async () => {
    const route = unsupported('LogSearch', 'GET', '/logs/search', 'no audit store');
    await expect(route.handler(call, undefined as never)).rejects.toMatchObject({ status: 501, message: 'no audit store' });
  });
});
