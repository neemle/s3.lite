// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

export type VersioningStatus = 'Enabled' | 'Suspended' | '';

/** The default retention a bucket with object lock gives to new objects. */
export interface DefaultRetention {
  mode: 'GOVERNANCE' | 'COMPLIANCE';
  unit: 'days' | 'years';
  validity: number;
}

/** The object lock configuration of a bucket. */
export interface ObjectLockConfiguration {
  enabled: boolean;
  retention?: DefaultRetention;
}

/** The versioning document of a bucket. */
export class VersioningXml {
  static build(enabled: boolean): string {
    return XmlText.document('VersioningConfiguration', XmlText.leaf('Status', enabled ? 'Enabled' : 'Suspended'));
  }

  /** A bucket that never had versioning has no status. */
  static parse(text: string): VersioningStatus {
    const status = XmlNode.parse(text).text('Status');
    return status === 'Enabled' || status === 'Suspended' ? status : '';
  }
}

/** The object lock document of a bucket. */
export class ObjectLockXml {
  static build(retention?: DefaultRetention): string {
    const unit = retention?.unit === 'years' ? 'Years' : 'Days';
    const rule = retention
      ? XmlText.tag('Rule', XmlText.tag('DefaultRetention', XmlText.leaf('Mode', retention.mode) + XmlText.leaf(unit, String(retention.validity))))
      : '';
    return XmlText.document('ObjectLockConfiguration', XmlText.leaf('ObjectLockEnabled', 'Enabled') + rule);
  }

  static parse(text: string): ObjectLockConfiguration {
    const root = XmlNode.parse(text);
    const enabled = root.text('ObjectLockEnabled') === 'Enabled';
    const defaults = root.children('Rule')[0]?.children('DefaultRetention')[0];
    if (!defaults) {
      return { enabled };
    }
    const years = Number(defaults.text('Years')) || 0;
    const mode = defaults.text('Mode') === 'COMPLIANCE' ? 'COMPLIANCE' : 'GOVERNANCE';
    return { enabled, retention: { mode, unit: years > 0 ? 'years' : 'days', validity: years > 0 ? years : Number(defaults.text('Days')) || 0 } };
  }
}

/** The default server side encryption of a bucket. */
export interface BucketEncryption {
  /** `AES256` (keys of the server) or `aws:kms` (a named key). */
  algorithm: string;
  /** The id of the key; empty for `AES256` and for the default key. */
  keyId: string;
}

/** The encryption document of a bucket. */
export class EncryptionXml {
  static build(encryption: BucketEncryption): string {
    const key = encryption.keyId ? XmlText.leaf('KMSMasterKeyID', encryption.keyId) : '';
    const defaults = XmlText.tag('ApplyServerSideEncryptionByDefault', XmlText.leaf('SSEAlgorithm', encryption.algorithm) + key);
    return XmlText.document('ServerSideEncryptionConfiguration', XmlText.tag('Rule', defaults));
  }

  static parse(text: string): BucketEncryption {
    const defaults = XmlNode.parse(text).children('Rule')[0]?.children('ApplyServerSideEncryptionByDefault')[0];
    return { algorithm: defaults?.text('SSEAlgorithm') ?? '', keyId: defaults?.text('KMSMasterKeyID') ?? '' };
  }
}
