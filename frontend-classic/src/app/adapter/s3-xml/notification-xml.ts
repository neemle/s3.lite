// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { XmlNode, XmlText } from './xml-node';

/** The three kinds of notification target an S3 document can name; this server uses queues, the others are kept as they are. */
export type SubscriptionKind = 'Queue' | 'Topic' | 'CloudFunction';

const KINDS: readonly SubscriptionKind[] = ['Queue', 'Topic', 'CloudFunction'];

/** One subscription of a bucket: events that go to one target, narrowed by a prefix and a suffix of the key. */
export interface Subscription {
  kind: SubscriptionKind;
  id: string;
  /** The resource name of the target. */
  arn: string;
  /** The S3 event names (`s3:ObjectCreated:*`). */
  events: string[];
  prefix: string;
  suffix: string;
}

/** The notification document of a bucket. */
export class NotificationXml {
  /** The subscriptions of the document; a bucket without any has an empty document. */
  static parse(text: string): Subscription[] {
    const root = XmlNode.parse(text);
    return KINDS.flatMap((kind) => root.children(`${kind}Configuration`).map((node) => NotificationXml.subscriptionOf(kind, node)));
  }

  /** The document that holds exactly these subscriptions (none clears the notifications of the bucket). */
  static build(subscriptions: readonly Subscription[]): string {
    return XmlText.document('NotificationConfiguration', KINDS.map((kind) => NotificationXml.configurations(kind, subscriptions)).join(''));
  }

  private static subscriptionOf(kind: SubscriptionKind, node: XmlNode): Subscription {
    const rules = node.children('Filter').flatMap((filter) => filter.children('S3Key').flatMap((key) => key.children('FilterRule')));
    const valueOf = (name: string): string => rules.find((rule) => rule.text('Name').toLowerCase() === name)?.text('Value') ?? '';
    return {
      kind,
      id: node.text('Id'),
      arn: node.text(kind),
      events: node.children('Event').map((event) => event.value),
      prefix: valueOf('prefix'),
      suffix: valueOf('suffix'),
    };
  }

  private static configurations(kind: SubscriptionKind, subscriptions: readonly Subscription[]): string {
    return subscriptions
      .filter((subscription) => subscription.kind === kind)
      .map((subscription) => {
        const id = subscription.id ? XmlText.leaf('Id', subscription.id) : '';
        const events = subscription.events.map((event) => XmlText.leaf('Event', event)).join('');
        return XmlText.tag(`${kind}Configuration`, id + XmlText.leaf(kind, subscription.arn) + events + NotificationXml.filter(subscription));
      })
      .join('');
  }

  private static filter(subscription: Subscription): string {
    const rule = (name: string, value: string): string => (value ? XmlText.tag('FilterRule', XmlText.leaf('Name', name) + XmlText.leaf('Value', value)) : '');
    const rules = rule('prefix', subscription.prefix) + rule('suffix', subscription.suffix);
    return rules ? XmlText.tag('Filter', XmlText.tag('S3Key', rules)) : '';
  }
}
