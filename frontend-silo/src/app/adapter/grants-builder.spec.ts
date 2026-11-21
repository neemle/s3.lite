// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import { hasPermission } from '../core/permissions/grants';
import { SCOPES } from '../core/permissions/scopes';
import accountAdmin from './fixtures/account-admin.json';
import accountCustom from './fixtures/account-custom.json';
import accountReadonly from './fixtures/account-readonly.json';
import accountReadwrite from './fixtures/account-readwrite.json';
import { GrantsBuilder } from './grants-builder';

describe('GrantsBuilder', () => {
  const builder = new GrantsBuilder();

  it('gives the administrator everything on the console key and on every bucket', () => {
    const grants = builder.build(accountAdmin.Policy);
    expect(grants['console-ui']).toEqual(expect.arrayContaining(['admin:*', 'kms:*', 's3:*', 's3tables:*']));
    expect(grants['arn:aws:s3:::*']).toContain('s3:*');
    expect(hasPermission(grants, 'console-ui', [SCOPES.adminListUsers])).toBe(true);
    expect(hasPermission(grants, 'any-bucket', [SCOPES.s3ListBucket])).toBe(true);
  });

  it('gives a user of the readwrite policy the buckets and no administration', () => {
    const grants = builder.build(accountReadwrite.Policy);
    expect(hasPermission(grants, 'alpha', [SCOPES.s3PutObject])).toBe(true);
    expect(hasPermission(grants, 'console-ui', [SCOPES.adminListUsers])).toBe(false);
  });

  it('lists only the actions of a read only user', () => {
    const grants = builder.build(accountReadonly.Policy);
    expect(grants['arn:aws:s3:::*']).toEqual(['s3:GetBucketLocation', 's3:GetObject']);
    expect(hasPermission(grants, 'alpha', [SCOPES.s3PutObject])).toBe(false);
  });

  it('keeps actions per resource for a custom policy, and an action with no resource only on the console key', () => {
    const grants = builder.build(accountCustom.Policy);
    expect(grants['arn:aws:s3:::alpha/*']).toEqual(['s3:GetObject', 's3:ListBucket']);
    expect(grants['console-ui']).toEqual(['s3:GetObject', 's3:ListBucket', 'admin:ListUsers']);
    expect(Object.keys(grants).sort()).toEqual(['arn:aws:s3:::alpha', 'arn:aws:s3:::alpha/*', 'console-ui']);
    expect(hasPermission(grants, 'console-ui', [SCOPES.adminListUsers])).toBe(true);
  });

  it('expands a wildcard action to the actions of the console it covers', () => {
    const grants = builder.build({ Statement: [{ Effect: 'Allow', Action: ['s3:Put*', 'admin:List?sers'], Resource: 'arn:aws:s3:::logs' }] });
    expect(grants['arn:aws:s3:::logs']).toEqual(['s3:Put*', 'admin:List?sers', 's3:PutObject', 'admin:ListUsers']);
  });

  it('reads one statement that is not in a list, and an action given as a text', () => {
    const grants = builder.build({ Statement: { Effect: 'Allow', Action: 's3:ListBucket', Resource: ['arn:aws:s3:::a', 'arn:aws:s3:::b'] } });
    expect(grants).toEqual({
      'arn:aws:s3:::a': ['s3:ListBucket'],
      'arn:aws:s3:::b': ['s3:ListBucket'],
      'console-ui': ['s3:ListBucket'],
    });
  });

  it('leaves out Deny statements and statements without actions', () => {
    const grants = builder.build({ Statement: [{ Effect: 'Deny', Action: ['s3:*'], Resource: ['*'] }, { Effect: 'Allow' }] });
    expect(grants).toEqual({ 'console-ui': [] });
  });

  it('gives nothing for no policy', () => {
    expect(builder.build(undefined)).toEqual({});
    expect(builder.build(null)).toEqual({});
    expect(builder.build({})).toEqual({});
  });
});
