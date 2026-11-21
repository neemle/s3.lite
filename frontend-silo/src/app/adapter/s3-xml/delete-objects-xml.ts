// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

/** An object, or one version of it, to delete. */
export interface DeleteTarget {
  key: string;
  versionId?: string;
}

/** An object the server refused to delete, with its reason. */
export interface DeleteFailure {
  key: string;
  versionId: string;
  code: string;
  message: string;
}

/** The body of DeleteObjects and the failures in its answer. */
export class DeleteObjectsXml {
  /** `Quiet` makes the server list only the failures. */
  static build(targets: readonly DeleteTarget[]): string {
    const objects = targets.map((target) => XmlText.tag('Object', XmlText.leaf('Key', target.key) + (target.versionId ? XmlText.leaf('VersionId', target.versionId) : ''))).join('');
    return XmlText.document('Delete', XmlText.tag('Quiet', 'true') + objects);
  }

  static parseFailures(text: string): DeleteFailure[] {
    return XmlNode.parse(text)
      .children('Error')
      .map((entry) => ({ key: entry.text('Key'), versionId: entry.text('VersionId'), code: entry.text('Code'), message: entry.text('Message') }));
  }
}
