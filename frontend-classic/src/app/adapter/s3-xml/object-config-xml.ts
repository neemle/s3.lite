// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

export type RetentionMode = 'GOVERNANCE' | 'COMPLIANCE';

/** The retention of one version of an object. */
export interface ObjectRetention {
  mode: RetentionMode;
  /** An ISO date time. */
  until: string;
}

export type LegalHoldStatus = 'ON' | 'OFF';

/** The retention document of an object version. */
export class RetentionXml {
  /** Without a retention the document is empty, which clears the retention on the server. */
  static build(retention?: ObjectRetention): string {
    const content = retention ? XmlText.leaf('Mode', retention.mode) + XmlText.leaf('RetainUntilDate', retention.until) : '';
    return XmlText.document('Retention', content);
  }

  static parse(text: string): ObjectRetention {
    const root = XmlNode.parse(text);
    return { mode: root.text('Mode') === 'COMPLIANCE' ? 'COMPLIANCE' : 'GOVERNANCE', until: root.text('RetainUntilDate') };
  }
}

/** The legal hold document of an object version. */
export class LegalHoldXml {
  static build(on: boolean): string {
    return XmlText.document('LegalHold', XmlText.leaf('Status', on ? 'ON' : 'OFF'));
  }

  static parse(text: string): LegalHoldStatus {
    return XmlNode.parse(text).text('Status') === 'ON' ? 'ON' : 'OFF';
  }
}

/** The tag set of an object. */
export class TaggingXml {
  static build(tags: Readonly<Record<string, string>>): string {
    const entries = Object.entries(tags).map(([key, value]) => XmlText.tag('Tag', XmlText.leaf('Key', key) + XmlText.leaf('Value', value)));
    return XmlText.document('Tagging', XmlText.tag('TagSet', entries.join('')));
  }

  static parse(text: string): Record<string, string> {
    const tags = XmlNode.parse(text).children('TagSet')[0]?.children('Tag') ?? [];
    return Object.fromEntries(tags.map((tag) => [tag.text('Key'), tag.text('Value')]));
  }
}
