// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode } from './xml-node';

/** One object, version or delete marker of a listing. */
export interface ListedObject {
  key: string;
  /** Empty in a listing that does not show versions. */
  versionId: string;
  latest: boolean;
  deleteMarker: boolean;
  size: number;
  modified: string;
  etag: string;
}

/** Where the next page of a listing starts: the query parameters to add to the same request. */
export type ListingCursor = Record<string, string>;

/** One page of a listing: the "folders" below the prefix, each ending in a slash, then the objects. */
export interface ListingPage {
  folders: string[];
  objects: ListedObject[];
  /** Absent on the last page. */
  next?: ListingCursor;
}

/** Reads the answers of ListObjectsV2 and of ListObjectVersions. */
export class ListingXml {
  /** ListObjectsV2: objects and folders, the continuation token when the listing is cut. */
  static parseObjects(text: string): ListingPage {
    const root = XmlNode.parse(text);
    const token = root.text('NextContinuationToken');
    return {
      folders: ListingXml.folders(root),
      objects: root.children('Contents').map((entry) => ListingXml.entry(entry, false)),
      next: root.text('IsTruncated') === 'true' && token ? { 'continuation-token': token } : undefined,
    };
  }

  /** ListObjectVersions: versions and delete markers, newest first inside a key; the markers of the next page. */
  static parseVersions(text: string): ListingPage {
    const root = XmlNode.parse(text);
    const key = root.text('NextKeyMarker');
    const version = root.text('NextVersionIdMarker');
    const objects = [
      ...root.children('Version').map((entry) => ListingXml.entry(entry, false)),
      ...root.children('DeleteMarker').map((entry) => ListingXml.entry(entry, true)),
    ];
    return {
      folders: ListingXml.folders(root),
      objects: objects.sort((first, second) => first.key.localeCompare(second.key) || second.modified.localeCompare(first.modified)),
      next: root.text('IsTruncated') === 'true' && key ? { 'key-marker': key, ...(version && { 'version-id-marker': version }) } : undefined,
    };
  }

  private static folders(root: XmlNode): string[] {
    return root.children('CommonPrefixes').map((prefix) => prefix.text('Prefix'));
  }

  private static entry(node: XmlNode, deleteMarker: boolean): ListedObject {
    return {
      key: node.text('Key'),
      versionId: node.text('VersionId'),
      latest: node.text('IsLatest') === 'true',
      deleteMarker,
      size: Number(node.text('Size')) || 0,
      modified: node.text('LastModified'),
      etag: node.text('ETag').replaceAll('"', ''),
    };
  }
}
