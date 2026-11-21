// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

/** A part of a multipart upload as the server stored it. */
export interface UploadedPart {
  number: number;
  etag: string;
}

/** The documents of a multipart upload. */
export class MultipartXml {
  static parseUploadId(text: string): string {
    return XmlNode.parse(text).text('UploadId');
  }

  /** The parts in the order of their numbers, as CompleteMultipartUpload wants them. */
  static buildComplete(parts: readonly UploadedPart[]): string {
    const entries = [...parts]
      .sort((first, second) => first.number - second.number)
      .map((part) => XmlText.tag('Part', XmlText.leaf('PartNumber', String(part.number)) + XmlText.leaf('ETag', part.etag)));
    return XmlText.document('CompleteMultipartUpload', entries.join(''));
  }
}
