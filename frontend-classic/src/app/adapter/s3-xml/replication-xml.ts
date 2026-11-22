// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

/** One rule of the replication document of a bucket. */
export interface ReplicationRule {
  id: string;
  enabled: boolean;
  priority: number;
  /** Only keys with this prefix are replicated; empty means all. */
  prefix: string;
  /** Only objects that carry one of these tags are replicated; none means all. */
  tags: Readonly<Record<string, string>>;
  /** What the rule names as the destination: the ARN of a remote target. */
  destination: string;
  storageClass: string;
  deleteMarkers: boolean;
  deletes: boolean;
  /** Changes of metadata of a replica are replicated back. */
  metadata: boolean;
  existingObjects: boolean;
}

/** The replication document of a bucket. */
export interface ReplicationDocument {
  /** The ARN of the single target of a document of the old kind; empty when each rule names its target (the element is required all the same). */
  role: string;
  rules: ReplicationRule[];
}

function flag(node: XmlNode | undefined, fallback: boolean): boolean {
  const status = node?.text('Status');
  return status ? status === 'Enabled' : fallback;
}

function statusOf(enabled: boolean): string {
  return enabled ? 'Enabled' : 'Disabled';
}

/** The replication document of a bucket. */
export class ReplicationXml {
  static parse(text: string): ReplicationDocument {
    const root = XmlNode.parse(text);
    return { role: root.text('Role'), rules: root.children('Rule').map((node) => ReplicationXml.ruleOf(node)) };
  }

  static build(document: ReplicationDocument): string {
    return XmlText.document('ReplicationConfiguration', XmlText.leaf('Role', document.role) + document.rules.map((rule) => ReplicationXml.ruleXml(rule)).join(''));
  }

  private static ruleOf(node: XmlNode): ReplicationRule {
    const filter = node.children('Filter')[0];
    const conditions = filter?.children('And')[0] ?? filter;
    const tags = conditions?.children('Tag') ?? [];
    const destination = node.children('Destination')[0];
    return {
      id: node.text('ID'),
      enabled: node.text('Status') === 'Enabled',
      priority: Number(node.text('Priority')) || 0,
      prefix: conditions?.text('Prefix') || node.text('Prefix'),
      tags: Object.fromEntries(tags.map((tag) => [tag.text('Key'), tag.text('Value')])),
      destination: destination?.text('Bucket') ?? '',
      storageClass: destination?.text('StorageClass') ?? '',
      deleteMarkers: flag(node.children('DeleteMarkerReplication')[0], false),
      deletes: flag(node.children('DeleteReplication')[0], false),
      metadata: flag(node.children('SourceSelectionCriteria')[0]?.children('ReplicaModifications')[0], true),
      existingObjects: flag(node.children('ExistingObjectReplication')[0], false),
    };
  }

  private static ruleXml(rule: ReplicationRule): string {
    const storageClass = rule.storageClass ? XmlText.leaf('StorageClass', rule.storageClass) : '';
    const id = rule.id ? XmlText.leaf('ID', rule.id) : '';
    return XmlText.tag(
      'Rule',
      id +
        XmlText.leaf('Status', statusOf(rule.enabled)) +
        XmlText.leaf('Priority', String(rule.priority)) +
        XmlText.tag('DeleteMarkerReplication', XmlText.leaf('Status', statusOf(rule.deleteMarkers))) +
        XmlText.tag('DeleteReplication', XmlText.leaf('Status', statusOf(rule.deletes))) +
        XmlText.tag('Destination', XmlText.leaf('Bucket', rule.destination) + storageClass) +
        XmlText.tag('SourceSelectionCriteria', XmlText.tag('ReplicaModifications', XmlText.leaf('Status', statusOf(rule.metadata)))) +
        ReplicationXml.filterXml(rule) +
        XmlText.tag('ExistingObjectReplication', XmlText.leaf('Status', statusOf(rule.existingObjects))),
    );
  }

  /** A prefix alone, one tag alone, or both together (and several tags) in an `And`: the forms the server accepts. */
  private static filterXml(rule: ReplicationRule): string {
    const tags = Object.entries(rule.tags).map(([key, value]) => XmlText.tag('Tag', XmlText.leaf('Key', key) + XmlText.leaf('Value', value)));
    if (tags.length === 0) {
      return XmlText.tag('Filter', XmlText.leaf('Prefix', rule.prefix));
    }
    if (tags.length === 1 && !rule.prefix) {
      return XmlText.tag('Filter', tags[0]);
    }
    return XmlText.tag('Filter', XmlText.tag('And', (rule.prefix ? XmlText.leaf('Prefix', rule.prefix) : '') + tags.join('')));
  }
}
