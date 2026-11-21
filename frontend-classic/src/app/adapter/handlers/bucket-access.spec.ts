// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it, vi } from 'vitest';
import { Handler } from '../console-call';
import accountAdmin from '../fixtures/account-admin.json';
import policyMcPrefix from '../fixtures/bucket/policy-mc-prefix.json';
import policyPublic from '../fixtures/bucket/policy-public.json';
import policyRules from '../fixtures/bucket/policy-rules.json';
import { PolicyRules } from '../policy/policy-rules';
import { S3Api } from '../signing/s3-api';
import { callOf, fakeServerClient } from '../testing/fake-server-client';
import { bucketAccessRoutes } from './bucket-access';

function handler(operation: string): Handler {
  return bucketAccessRoutes.find((route) => route.operation === operation)!.handler;
}

function fakeS3(stored: string | null = null) {
  const s3 = {
    bucketPolicy: vi.fn().mockResolvedValue(stored),
    setBucketPolicy: vi.fn().mockResolvedValue(undefined),
    deleteBucketPolicy: vi.fn().mockResolvedValue(undefined),
  };
  const { client, admin } = fakeServerClient({}, [{ provide: S3Api, useValue: s3 }]);
  admin.account.mockResolvedValue(accountAdmin);
  return { s3, client };
}

/** The policy stored for the bucket `alpha` the way the recorded ones are for `fx-admin`. */
const forAlpha = (fixture: { body: string }) => fixture.body.replaceAll('fx-admin', 'alpha');
const rulesCall = (body: unknown = null) => callOf({ params: { bucket: 'alpha' }, body });
const rulesOf = (json: string) => PolicyRules.parse('alpha', json).rules();

describe('BucketSetPolicy', () => {
  const policyCall = (body: unknown) => callOf({ params: { name: 'alpha' }, body });

  it('removes the policy for a private bucket and answers with the bucket', async () => {
    const { s3, client } = fakeS3();
    expect(await handler('BucketSetPolicy')(policyCall({ access: 'PRIVATE' }), client)).toMatchObject({ name: 'alpha', access: 'PRIVATE' });
    expect(s3.deleteBucketPolicy).toHaveBeenCalledExactlyOnceWith('alpha');
    expect(s3.setBucketPolicy).not.toHaveBeenCalled();
  });

  it('writes the policy that lets anyone read for a public bucket', async () => {
    const { s3, client } = fakeS3();
    await handler('BucketSetPolicy')(policyCall({ access: 'PUBLIC' }), client);
    const [bucket, text] = s3.setBucketPolicy.mock.calls[0] as [string, string];
    expect(bucket).toBe('alpha');
    expect(PolicyRules.parse('alpha', text).kind()).toBe('PUBLIC');
    expect(JSON.parse(text).Statement[2].Resource).toEqual(['arn:aws:s3:::alpha/*']);
  });

  it('takes the document of a custom policy as it is, and refuses text that is not JSON', async () => {
    const { s3, client } = fakeS3();
    const document = '{"Version":"2012-10-17","Statement":[]}';
    await handler('BucketSetPolicy')(policyCall({ access: 'CUSTOM', definition: document }), client);
    expect(s3.setBucketPolicy).toHaveBeenCalledExactlyOnceWith('alpha', document);
    await expect(handler('BucketSetPolicy')(policyCall({ access: 'CUSTOM', definition: 'nope' }), client)).rejects.toMatchObject({ status: 400 });
    await expect(handler('BucketSetPolicy')(policyCall({ access: 'CUSTOM' }), client)).rejects.toMatchObject({ status: 400 });
    expect(s3.setBucketPolicy).toHaveBeenCalledOnce();
  });
});

describe('the anonymous access rules of a bucket', () => {
  it('lists the rules of the stored policies (recorded): the whole bucket is shown as a slash', async () => {
    const { client } = fakeS3(forAlpha(policyPublic));
    expect(await handler('ListAccessRulesWithBucket')(rulesCall(), client)).toEqual({ accessRules: [{ prefix: '/', access: 'readonly' }], total: 1 });
    const second = fakeS3(forAlpha(policyRules));
    expect(await handler('ListAccessRulesWithBucket')(rulesCall(), second.client)).toEqual({
      accessRules: [
        { prefix: 'pub/', access: 'readonly' },
        { prefix: 'up/', access: 'writeonly' },
      ],
      total: 2,
    });
    const none = fakeS3();
    expect(await handler('ListAccessRulesWithBucket')(rulesCall(), none.client)).toEqual({ accessRules: [], total: 0 });
  });

  it('adds a rule to the policy that is there, writing a star or a slash as the whole bucket', async () => {
    const { s3, client } = fakeS3(forAlpha(policyMcPrefix));
    expect(await handler('SetAccessRuleWithBucket')(rulesCall({ prefix: ' photos/* ', access: 'readwrite' }), client)).toBe(true);
    expect(rulesOf(s3.setBucketPolicy.mock.calls[0][1])).toEqual([
      { prefix: 'docs', access: 'readonly' },
      { prefix: 'photos/', access: 'readwrite' },
    ]);
    await handler('SetAccessRuleWithBucket')(rulesCall({ prefix: '/', access: 'readonly' }), client);
    await handler('SetAccessRuleWithBucket')(rulesCall({ prefix: '*', access: 'writeonly' }), client);
    await handler('SetAccessRuleWithBucket')(rulesCall({ prefix: '', access: 'writeonly' }), client);
    expect(rulesOf(s3.setBucketPolicy.mock.calls[1][1])[0]).toEqual({ prefix: '', access: 'readonly' });
    expect(rulesOf(s3.setBucketPolicy.mock.calls[2][1])[0]).toEqual({ prefix: '', access: 'writeonly' });
    expect(rulesOf(s3.setBucketPolicy.mock.calls[3][1])[0]).toEqual({ prefix: '', access: 'writeonly' });
    // No prefix at all means the whole bucket too.
    await handler('SetAccessRuleWithBucket')(rulesCall({ access: 'readonly' }), client);
    expect(rulesOf(s3.setBucketPolicy.mock.calls[4][1])[0]).toEqual({ prefix: '', access: 'readonly' });
  });

  it('refuses an access level that is none of the three, and a missing one', async () => {
    const { s3, client } = fakeS3();
    await expect(handler('SetAccessRuleWithBucket')(rulesCall({ prefix: 'x', access: 'full' }), client)).rejects.toMatchObject({ status: 400 });
    await expect(handler('SetAccessRuleWithBucket')(rulesCall({ prefix: 'x' }), client)).rejects.toMatchObject({ status: 400 });
    expect(s3.setBucketPolicy).not.toHaveBeenCalled();
  });

  it('takes a rule away, and deletes the policy when no rule is left', async () => {
    const { s3, client } = fakeS3(forAlpha(policyRules));
    expect(await handler('DeleteAccessRuleWithBucket')(rulesCall({ prefix: 'up/' }), client)).toBe(true);
    expect(rulesOf(s3.setBucketPolicy.mock.calls[0][1])).toEqual([{ prefix: 'pub/', access: 'readonly' }]);
    const last = fakeS3(forAlpha(policyPublic));
    await handler('DeleteAccessRuleWithBucket')(rulesCall({ prefix: '/' }), last.client);
    expect(last.s3.deleteBucketPolicy).toHaveBeenCalledExactlyOnceWith('alpha');
    await handler('DeleteAccessRuleWithBucket')(rulesCall({}), last.client);
    expect(last.s3.deleteBucketPolicy).toHaveBeenCalledTimes(2);
  });
});
