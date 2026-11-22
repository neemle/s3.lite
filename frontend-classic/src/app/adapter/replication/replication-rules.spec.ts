// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminApi } from '../admin-api';
import targets from '../fixtures/replication/targets-list.json';
import two from '../fixtures/replication/replication-two.json';
import { ReplicationDocument, ReplicationRule, ReplicationXml } from '../s3-xml/replication-xml';
import { S3Api } from '../signing/s3-api';
import { ReplicationRules } from './replication-rules';
import { TargetRecord } from './target-records';

const recordedTargets = JSON.parse(targets.body) as TargetRecord[];
const recordedRules = ReplicationXml.parse(two.body);

function ruleOf(id: string, destination: string, priority: number): ReplicationRule {
  return { id, enabled: true, priority, prefix: '', tags: {}, destination, storageClass: '', deleteMarkers: false, deletes: false, metadata: true, existingObjects: false };
}

describe('ReplicationRules', () => {
  let document: ReplicationDocument;
  const replication = vi.fn();
  const setReplication = vi.fn();
  const deleteReplication = vi.fn();
  const replicationTargets = vi.fn();
  const removeReplicationTarget = vi.fn();
  let rules: ReplicationRules;

  beforeEach(() => {
    document = { role: '', rules: [ruleOf('a', 'arn:a', 1), ruleOf('b', 'arn:b', 2)] };
    replication.mockReset().mockImplementation(() => Promise.resolve(document));
    setReplication.mockReset().mockImplementation((_bucket: string, next: ReplicationDocument) => {
      document = next;
      return Promise.resolve();
    });
    deleteReplication.mockReset().mockImplementation(() => {
      document = { role: '', rules: [] };
      return Promise.resolve();
    });
    replicationTargets.mockReset().mockResolvedValue([]);
    removeReplicationTarget.mockReset().mockResolvedValue(undefined);
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: S3Api, useValue: { replication, setReplication, deleteReplication } },
        { provide: AdminApi, useValue: { replicationTargets, removeReplicationTarget } },
      ],
    });
    rules = TestBed.inject(ReplicationRules);
  });

  it('lists the rules of a recorded document with what the targets say', async () => {
    document = recordedRules;
    replicationTargets.mockResolvedValue(recordedTargets);
    const listed = await rules.list('fx-src');
    expect(listed.map((rule) => [rule.id, rule.priority, rule.destination?.bucket])).toEqual([
      ['docs', 5, 'fx-dst'],
      ['tagged', 7, 'fx-loop-dst'],
    ]);
    expect(listed[0]).toMatchObject({ prefix: 'docs/', tags: 'team=blue&tier=gold', healthCheckPeriod: 30 });
  });

  it('shows one rule, and says so when the bucket has none with that id', async () => {
    expect((await rules.one('b', 'b')).id).toBe('b');
    await expect(rules.one('b', 'zzz')).rejects.toMatchObject({ status: 404 });
  });

  it('adds a rule to the others; the targets are kept', async () => {
    await rules.add('b', ruleOf('c', 'arn:c', 3));
    expect(document.rules.map((rule) => rule.id)).toEqual(['a', 'b', 'c']);
    expect(removeReplicationTarget).not.toHaveBeenCalled();
  });

  it('keeps the role of the document it changes', async () => {
    document = { role: 'arn:role', rules: [ruleOf('a', 'arn:a', 1)] };
    await rules.add('b', ruleOf('c', 'arn:a', 2));
    expect(setReplication.mock.calls[0][1].role).toBe('arn:role');
  });

  it('takes the new target back when adding the rule fails, and tells what went wrong', async () => {
    document = { role: '', rules: [] };
    setReplication.mockRejectedValueOnce(new Error('same priority'));
    await expect(rules.add('b', ruleOf('c', 'arn:c', 1))).rejects.toThrow('same priority');
    expect(removeReplicationTarget).toHaveBeenCalledWith('b', 'arn:c');
  });

  it('tells the first failure even when the clean up fails as well', async () => {
    setReplication.mockRejectedValueOnce(new Error('same priority'));
    removeReplicationTarget.mockRejectedValueOnce(new Error('gone'));
    await expect(rules.add('b', ruleOf('c', 'arn:c', 1))).rejects.toThrow('same priority');
  });

  it('edits one rule and leaves the others', async () => {
    await rules.edit('b', 'b', { priority: 8, ruleState: false });
    expect(document.rules.map((rule) => [rule.id, rule.priority, rule.enabled])).toEqual([
      ['a', 1, true],
      ['b', 8, false],
    ]);
    await expect(rules.edit('b', 'zzz', {})).rejects.toMatchObject({ status: 404 });
  });

  it('removes rules and then the targets that no rule names any more', async () => {
    await rules.remove('b', ['a']);
    expect(document.rules.map((rule) => rule.id)).toEqual(['b']);
    expect(removeReplicationTarget).toHaveBeenCalledTimes(1);
    expect(removeReplicationTarget).toHaveBeenCalledWith('b', 'arn:a');
  });

  it('keeps a target that another rule still names', async () => {
    document = { role: '', rules: [ruleOf('a', 'arn:shared', 1), ruleOf('b', 'arn:shared', 2), ruleOf('c', 'arn:c', 3)] };
    await rules.remove('b', ['a']);
    expect(removeReplicationTarget).not.toHaveBeenCalled();
  });

  it('refuses to remove a rule the bucket does not have, and changes nothing', async () => {
    await expect(rules.remove('b', ['a', 'zzz'])).rejects.toMatchObject({ status: 404 });
    expect(setReplication).not.toHaveBeenCalled();
  });

  it('removes the whole document when no rule is left, which the server does with every target', async () => {
    await rules.remove('b', ['a', 'b']);
    expect(deleteReplication).toHaveBeenCalledWith('b');
    await rules.removeAll('b');
    expect(removeReplicationTarget).not.toHaveBeenCalled();
    expect(setReplication).not.toHaveBeenCalled();
  });
});
