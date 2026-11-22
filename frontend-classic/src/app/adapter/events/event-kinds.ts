// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { NotificationEventType } from '../../api/models/notification-event-type';

interface EventKind {
  readonly type: NotificationEventType;
  /** What a subscription asks for when the console sets this kind. */
  readonly s3Events: readonly string[];
  /** Every S3 event that belongs to this kind starts like this. */
  readonly prefixes: readonly string[];
}

const KINDS: readonly EventKind[] = [
  { type: 'put', s3Events: ['s3:ObjectCreated:*'], prefixes: ['s3:ObjectCreated:'] },
  { type: 'delete', s3Events: ['s3:ObjectRemoved:*'], prefixes: ['s3:ObjectRemoved:'] },
  { type: 'get', s3Events: ['s3:ObjectAccessed:*'], prefixes: ['s3:ObjectAccessed:'] },
  { type: 'replica', s3Events: ['s3:Replication:*'], prefixes: ['s3:Replication:'] },
  { type: 'ilm', s3Events: ['s3:ObjectTransition:*'], prefixes: ['s3:ObjectTransition:', 's3:ObjectRestore:'] },
  { type: 'scanner', s3Events: ['s3:Scanner:ManyVersions', 's3:Scanner:LargeVersions', 's3:Scanner:BigPrefix'], prefixes: ['s3:Scanner:'] },
];

/** The six kinds of events of the console and the S3 event names they stand for. */
export class EventKinds {
  /** The S3 event names for the kinds, each name once, in the order of the kinds. */
  static s3Events(types: readonly NotificationEventType[]): string[] {
    return KINDS.filter((kind) => types.includes(kind.type)).flatMap((kind) => kind.s3Events);
  }

  /** The kinds the S3 event names belong to, each kind once, in the order of the kinds; names of no kind (bucket events) are left out. */
  static typesOf(s3Events: readonly string[]): NotificationEventType[] {
    return KINDS.filter((kind) => s3Events.some((event) => kind.prefixes.some((prefix) => event.startsWith(prefix)))).map((kind) => kind.type);
  }
}
