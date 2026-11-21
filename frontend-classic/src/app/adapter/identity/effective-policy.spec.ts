// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it } from 'vitest';
import groupDevs from '../fixtures/identity/group-devs.json';
import groupOps from '../fixtures/identity/group-ops.json';
import policies from '../fixtures/identity/policies.json';
import userAlice from '../fixtures/identity/user-alice.json';
import { FakeIdentityApi, bodyOf } from '../testing/fake-identity-api';
import { EffectivePolicy } from './effective-policy';

describe('EffectivePolicy', () => {
  let api: FakeIdentityApi;
  let effective: EffectivePolicy;

  beforeEach(() => {
    api = new FakeIdentityApi();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [api.provider()] });
    effective = TestBed.inject(EffectivePolicy);
    api.policies.mockResolvedValue(bodyOf(policies));
  });

  it('adds up the policies of the user and of its groups into one document', async () => {
    api.user.mockResolvedValue(bodyOf(userAlice));
    api.group.mockImplementation((group: string) => Promise.resolve(group === 'devs' ? bodyOf(groupDevs) : { name: group }));
    const document = JSON.parse(await effective.ofUser('alice')) as { Version: string; Statement: { Action: string[] }[] };
    expect(document.Version).toBe('2012-10-17');
    // readwrite and fx-photos of the user, readonly of the group devs; the group staff has none.
    expect(document.Statement.map((statement) => statement.Action.join())).toEqual(['s3:*', 's3:GetObject,s3:ListBucket', 's3:GetBucketLocation,s3:GetObject']);
  });

  it('leaves out a disabled group and a policy that no longer exists, and names each policy once', async () => {
    api.user.mockResolvedValue({ policyName: 'readonly,ghost', memberOf: ['ops', 'devs'] });
    api.group.mockImplementation((group: string) => Promise.resolve(group === 'ops' ? { ...bodyOf<object>(groupOps), policy: 'readwrite' } : bodyOf(groupDevs)));
    const document = JSON.parse(await effective.ofUser('bob')) as { Statement: unknown[] };
    expect(document.Statement).toHaveLength(1);
  });

  it('accepts a policy whose statement is one object and a user that has no policy at all', async () => {
    api.policies.mockResolvedValue({ single: { Statement: { Effect: 'Allow' } }, empty: {} });
    api.user.mockResolvedValue({ policyName: 'single,empty' });
    expect(JSON.parse(await effective.ofUser('x'))).toEqual({ Version: '2012-10-17', Statement: [{ Effect: 'Allow' }] });
    api.user.mockResolvedValue({});
    expect(JSON.parse(await effective.ofUser('y'))).toEqual({ Version: '2012-10-17', Statement: [] });
  });
});
