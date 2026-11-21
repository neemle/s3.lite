// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import lockDays from '../fixtures/s3/object-lock-with-days.json';
import lockEnabled from '../fixtures/s3/object-lock-enabled.json';
import lockRule from '../fixtures/s3/object-lock-with-rule.json';
import versioningEnabled from '../fixtures/s3/versioning-enabled.json';
import versioningUnset from '../fixtures/s3/versioning-unset.json';
import encryptionAes256 from '../fixtures/bucket/encryption-aes256.json';
import encryptionKms from '../fixtures/bucket/encryption-kms.json';
import { EncryptionXml, ObjectLockXml, VersioningXml } from './bucket-config-xml';

describe('VersioningXml', () => {
  it('builds the document that enables or suspends', () => {
    expect(VersioningXml.build(true)).toBe('<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>');
    expect(VersioningXml.build(false)).toContain('<Status>Suspended</Status>');
  });

  it('reads the status of a recorded answer; a bucket that never had versioning has none', () => {
    expect(VersioningXml.parse(versioningEnabled.body)).toBe('Enabled');
    expect(VersioningXml.parse(versioningUnset.body)).toBe('');
    expect(VersioningXml.parse('<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>')).toBe('Suspended');
    expect(VersioningXml.parse('<VersioningConfiguration><Status>Other</Status></VersioningConfiguration>')).toBe('');
  });
});

describe('ObjectLockXml', () => {
  it('builds the lock with and without a default retention, in days or years', () => {
    expect(ObjectLockXml.build()).toBe('<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>');
    expect(ObjectLockXml.build({ mode: 'GOVERNANCE', unit: 'days', validity: 3 })).toContain('<DefaultRetention><Mode>GOVERNANCE</Mode><Days>3</Days></DefaultRetention>');
    expect(ObjectLockXml.build({ mode: 'COMPLIANCE', unit: 'years', validity: 2 })).toContain('<DefaultRetention><Mode>COMPLIANCE</Mode><Years>2</Years></DefaultRetention>');
  });

  it('reads recorded answers: a lock without rule, in days, in years', () => {
    expect(ObjectLockXml.parse(lockEnabled.body)).toEqual({ enabled: true });
    expect(ObjectLockXml.parse(lockDays.body)).toEqual({ enabled: true, retention: { mode: 'GOVERNANCE', unit: 'days', validity: 3 } });
    expect(ObjectLockXml.parse(lockRule.body)).toEqual({ enabled: true, retention: { mode: 'COMPLIANCE', unit: 'years', validity: 2 } });
  });

  it('copes with a rule that names neither a mode nor a time, and a lock that is not enabled', () => {
    expect(ObjectLockXml.parse('<ObjectLockConfiguration><Rule><DefaultRetention/></Rule></ObjectLockConfiguration>')).toEqual({ enabled: false, retention: { mode: 'GOVERNANCE', unit: 'days', validity: 0 } });
  });
});

describe('EncryptionXml', () => {
  it('builds the document of a default encryption with the keys of the server, and with a named key', () => {
    expect(EncryptionXml.build({ algorithm: 'AES256', keyId: '' })).toBe(
      '<ServerSideEncryptionConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>',
    );
    expect(EncryptionXml.build({ algorithm: 'aws:kms', keyId: 'my<key>' })).toContain('<SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>my&lt;key&gt;</KMSMasterKeyID>');
  });

  it('reads the recorded answers of the server', () => {
    expect(EncryptionXml.parse(encryptionAes256.body)).toEqual({ algorithm: 'AES256', keyId: '' });
    expect(EncryptionXml.parse(encryptionKms.body)).toEqual({ algorithm: 'aws:kms', keyId: 'test-key' });
  });

  it('reads a document without a rule as no algorithm', () => {
    expect(EncryptionXml.parse('<ServerSideEncryptionConfiguration/>')).toEqual({ algorithm: '', keyId: '' });
  });
});
