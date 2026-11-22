// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import targets from '../fixtures/replication/targets-list.json';
import { ReplicationRule } from '../s3-xml/replication-xml';
import { consoleRuleOf, editedRuleOf, newRuleOf, remoteBucketOf, tagsOf, tagsText, targetOf } from './reshape';
import { TargetRecord } from './target-records';

const recorded = JSON.parse(targets.body) as TargetRecord[];
const request = { accessKey: 'AK', secretKey: 'SK', targetURL: 'http://host:9000', region: 'us-east-1', bandwidth: 0, healthCheckPeriod: 30, syncMode: 'async' as const };

const RULE: ReplicationRule = {
  id: 'r1',
  enabled: true,
  priority: 2,
  prefix: 'docs/',
  tags: { team: 'blue' },
  destination: 'arn:x',
  storageClass: 'STANDARD',
  deleteMarkers: true,
  deletes: false,
  metadata: true,
  existingObjects: false,
};

describe('tags', () => {
  it('reads and writes the tags of the console', () => {
    expect(tagsOf('a=1&b=two')).toEqual({ a: '1', b: 'two' });
    expect(tagsOf('')).toEqual({});
    expect(tagsOf(undefined)).toEqual({});
    expect(tagsText({ a: '1', b: 'x y' })).toBe('a=1&b=x+y');
    expect(tagsText({})).toBe('');
  });
});

describe('targetOf', () => {
  it('turns the URL of the request into host and scheme, and the period into nanoseconds', () => {
    expect(targetOf(request, 'src', 'dst')).toEqual({
      sourcebucket: 'src',
      endpoint: 'host:9000',
      credentials: { accessKey: 'AK', secretKey: 'SK' },
      targetbucket: 'dst',
      secure: false,
      type: 'replication',
      region: 'us-east-1',
      bandwidthlimit: undefined,
      replicationSync: false,
      healthCheckDuration: 30_000_000_000,
    });
  });

  it('marks a secure target, a synchronous one, a limit, and leaves out what is not asked for', () => {
    const target = targetOf({ ...request, targetURL: 'https://s3.example.com', syncMode: 'sync', bandwidth: 104_857_600, region: '', healthCheckPeriod: undefined }, 'src', 'dst');
    expect(target).toMatchObject({ endpoint: 's3.example.com', secure: true, replicationSync: true, bandwidthlimit: 104_857_600, region: undefined, healthCheckDuration: undefined });
  });
});

describe('remoteBucketOf', () => {
  it('shows a recorded target as a remote bucket without its secret', () => {
    const remote = remoteBucketOf(recorded[0], 'fx-src');
    expect(remote).toMatchObject({ accessKey: 'admin', sourceBucket: 'fx-src', targetBucket: 'fx-dst', service: 'replication', syncMode: 'async', healthCheckPeriod: 30, bandwidth: 0, targetURL: expect.stringMatching(/^http:\/\/.+:9000$/) });
    expect(remote.remoteARN).toMatch(/^arn:minio:replication:/);
    expect(remote.secretKey).toBeUndefined();
  });

  it('copes with a target that tells little: offline, synchronous, secure', () => {
    expect(remoteBucketOf({ endpoint: 'h', targetbucket: 't', secure: true, type: 'replication', isOnline: false, replicationSync: true }, 's')).toEqual({
      accessKey: '',
      bandwidth: 0,
      healthCheckPeriod: 0,
      remoteARN: '',
      service: 'replication',
      sourceBucket: 's',
      status: 'offline',
      syncMode: 'sync',
      targetBucket: 't',
      targetURL: 'https://h',
    });
    expect(remoteBucketOf({ endpoint: 'h', targetbucket: 't', secure: false, type: 'replication', isOnline: true }, 's').status).toBe('online');
  });
});

describe('consoleRuleOf', () => {
  it('shows a rule with what its target says', () => {
    expect(consoleRuleOf(RULE, { ...recorded[0], bandwidthlimit: 100, replicationSync: true })).toEqual({
      id: 'r1',
      priority: 2,
      status: 'Enabled',
      prefix: 'docs/',
      tags: 'team=blue',
      storageClass: 'STANDARD',
      destination: { bucket: 'fx-dst' },
      delete_marker_replication: true,
      deletes_replication: false,
      metadata_replication: true,
      existingObjects: false,
      bandwidth: '100',
      healthCheckPeriod: 30,
      syncMode: 'sync',
    });
  });

  it('shows a disabled rule whose target is gone with the destination the rule names', () => {
    expect(consoleRuleOf({ ...RULE, enabled: false }, undefined)).toMatchObject({ status: 'Disabled', destination: { bucket: 'arn:x' }, bandwidth: '0', healthCheckPeriod: 0, syncMode: 'async' });
  });
});

describe('newRuleOf and editedRuleOf', () => {
  it('makes an enabled rule from the request, with defaults for what it leaves out', () => {
    expect(newRuleOf({ ...request, bucketsRelation: [], priority: 4, prefix: 'p/', tags: 'k=v', storageClass: 'STANDARD', replicateDeleteMarkers: true, replicateDeletes: true, replicateMetadata: true, replicateExistingObjects: true }, 'id1', 'arn:y')).toEqual({
      id: 'id1',
      enabled: true,
      priority: 4,
      prefix: 'p/',
      tags: { k: 'v' },
      destination: 'arn:y',
      storageClass: 'STANDARD',
      deleteMarkers: true,
      deletes: true,
      metadata: true,
      existingObjects: true,
    });
    expect(newRuleOf({ ...request, bucketsRelation: [] }, 'id2', 'arn:z')).toEqual({ id: 'id2', enabled: true, priority: 1, prefix: '', tags: {}, destination: 'arn:z', storageClass: '', deleteMarkers: false, deletes: false, metadata: false, existingObjects: false });
  });

  it('changes what the edit says and keeps the rest (and the destination)', () => {
    expect(editedRuleOf(RULE, { ruleState: false, priority: 9, prefix: '', tags: '', storageClass: '', replicateDeleteMarkers: false, replicateDeletes: true, replicateMetadata: false, replicateExistingObjects: true, arn: 'arn:other' })).toEqual({
      ...RULE,
      enabled: false,
      priority: 9,
      prefix: '',
      tags: {},
      storageClass: '',
      deleteMarkers: false,
      deletes: true,
      metadata: false,
      existingObjects: true,
    });
    expect(editedRuleOf(RULE, {})).toEqual(RULE);
  });
});
