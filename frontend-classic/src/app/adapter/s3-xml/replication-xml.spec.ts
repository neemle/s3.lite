// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import one from '../fixtures/replication/replication-one.json';
import two from '../fixtures/replication/replication-two.json';
import { ReplicationRule, ReplicationXml } from './replication-xml';

const RULE: ReplicationRule = {
  id: 'r',
  enabled: true,
  priority: 3,
  prefix: '',
  tags: {},
  destination: 'arn:minio:replication:us-east-1:id:bucket',
  storageClass: '',
  deleteMarkers: false,
  deletes: false,
  metadata: true,
  existingObjects: false,
};

describe('ReplicationXml', () => {
  it('reads a recorded rule of the console (no filter)', () => {
    const { role, rules } = ReplicationXml.parse(one.body);
    expect(role).toBe('');
    expect(rules).toHaveLength(1);
    expect(rules[0]).toMatchObject({ id: 'all', enabled: true, priority: 1, prefix: '', tags: {}, storageClass: '', deleteMarkers: true, deletes: false, metadata: true, existingObjects: false });
    expect(rules[0].destination).toMatch(/^arn:minio:replication:us-east-1:[0-9a-f-]+:fx-dst$/);
  });

  it('reads recorded rules with an And filter (prefix and two tags) and with a single tag', () => {
    const { rules } = ReplicationXml.parse(two.body);
    expect(rules.map((rule) => [rule.id, rule.priority, rule.prefix, rule.tags, rule.deleteMarkers])).toEqual([
      ['docs', 5, 'docs/', { team: 'blue', tier: 'gold' }, true],
      ['tagged', 7, '', { team: 'red' }, false],
    ]);
  });

  it('reads the old form: a prefix on the rule itself, a role, missing switches that have defaults, disabled rules', () => {
    const text =
      '<ReplicationConfiguration><Role>arn:r</Role><Rule><Status>Disabled</Status><Prefix>old/</Prefix>' +
      '<Destination><Bucket>arn:aws:s3:::dest</Bucket><StorageClass>STANDARD</StorageClass></Destination></Rule></ReplicationConfiguration>';
    expect(ReplicationXml.parse(text)).toEqual({
      role: 'arn:r',
      rules: [{ id: '', enabled: false, priority: 0, prefix: 'old/', tags: {}, destination: 'arn:aws:s3:::dest', storageClass: 'STANDARD', deleteMarkers: false, deletes: false, metadata: true, existingObjects: false }],
    });
  });

  it('reads a rule that has no destination', () => {
    expect(ReplicationXml.parse('<ReplicationConfiguration><Rule><Status>Enabled</Status></Rule></ReplicationConfiguration>').rules[0]).toMatchObject({ destination: '', storageClass: '', prefix: '' });
  });

  it('builds a rule with the empty role the server insists on and a prefix filter', () => {
    const text = ReplicationXml.build({ role: '', rules: [RULE] });
    expect(text).toContain('<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Role></Role><Rule><ID>r</ID><Status>Enabled</Status><Priority>3</Priority>');
    expect(text).toContain('<DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Disabled</Status></DeleteReplication>');
    expect(text).toContain('<Destination><Bucket>arn:minio:replication:us-east-1:id:bucket</Bucket></Destination>');
    expect(text).toContain('<SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><Filter><Prefix></Prefix></Filter>');
    expect(text).toContain('<ExistingObjectReplication><Status>Disabled</Status></ExistingObjectReplication></Rule>');
  });

  it('builds the filter the server accepts: a prefix, one tag, or an And of prefix and tags', () => {
    const filter = (rule: Partial<ReplicationRule>): string => /<Filter>.*<\/Filter>/.exec(ReplicationXml.build({ role: '', rules: [{ ...RULE, ...rule }] }))![0];
    expect(filter({ prefix: 'a/' })).toBe('<Filter><Prefix>a/</Prefix></Filter>');
    expect(filter({ tags: { k: 'v' } })).toBe('<Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter>');
    expect(filter({ prefix: 'a/', tags: { k: 'v' } })).toBe('<Filter><And><Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter>');
    expect(filter({ tags: { k: 'v', l: 'w' } })).toBe('<Filter><And><Tag><Key>k</Key><Value>v</Value></Tag><Tag><Key>l</Key><Value>w</Value></Tag></And></Filter>');
  });

  it('builds a rule without an id, with a storage class and all switches on, and escapes text', () => {
    const text = ReplicationXml.build({ role: 'arn:r', rules: [{ ...RULE, id: '', enabled: false, storageClass: 'STANDARD', deleteMarkers: true, deletes: true, metadata: false, existingObjects: true, prefix: 'a&b' }] });
    expect(text).toContain('<Role>arn:r</Role><Rule><Status>Disabled</Status>');
    expect(text).toContain('<Bucket>arn:minio:replication:us-east-1:id:bucket</Bucket><StorageClass>STANDARD</StorageClass>');
    expect(text).toContain('<ReplicaModifications><Status>Disabled</Status>');
    expect(text).toContain('<ExistingObjectReplication><Status>Enabled</Status>');
    expect(text).toContain('<Prefix>a&amp;b</Prefix>');
  });

  it('writes what it reads', () => {
    const document = ReplicationXml.parse(two.body);
    expect(ReplicationXml.parse(ReplicationXml.build(document))).toEqual(document);
  });
});
