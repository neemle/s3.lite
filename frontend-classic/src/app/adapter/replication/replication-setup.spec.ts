// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminApi } from '../admin-api';
import { ReplicationRules } from './replication-rules';
import { ReplicationSetup } from './replication-setup';
import { RuleIds } from './rule-ids';

const request = { accessKey: 'AK', secretKey: 'SK', targetURL: 'http://host:9000', region: 'us-east-1', priority: 3, bucketsRelation: [{ originBucket: 'one', destinationBucket: 'dst1' }, { originBucket: 'two', destinationBucket: 'dst2' }] };

describe('ReplicationSetup', () => {
  const setReplicationTarget = vi.fn();
  const add = vi.fn();
  let setup: ReplicationSetup;

  beforeEach(() => {
    setReplicationTarget.mockReset().mockImplementation((bucket: string) => Promise.resolve(`arn:${bucket}`));
    add.mockReset().mockResolvedValue(undefined);
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: AdminApi, useValue: { setReplicationTarget } },
        { provide: ReplicationRules, useValue: { add } },
        { provide: RuleIds, useValue: { next: vi.fn().mockReturnValueOnce('id-1').mockReturnValueOnce('id-2') } },
      ],
    });
    setup = TestBed.inject(ReplicationSetup);
  });

  it('makes a target and a rule for each pair of buckets and reports each pair', async () => {
    expect(await setup.apply(request)).toEqual({
      replicationState: [
        { originBucket: 'one', targetBucket: 'dst1', errorString: '' },
        { originBucket: 'two', targetBucket: 'dst2', errorString: '' },
      ],
    });
    expect(setReplicationTarget).toHaveBeenCalledWith('one', expect.objectContaining({ sourcebucket: 'one', targetbucket: 'dst1', endpoint: 'host:9000' }));
    expect(add).toHaveBeenNthCalledWith(1, 'one', expect.objectContaining({ id: 'id-1', destination: 'arn:one', priority: 3 }));
    expect(add).toHaveBeenNthCalledWith(2, 'two', expect.objectContaining({ id: 'id-2', destination: 'arn:two' }));
  });

  it('reports a pair that fails and goes on with the others', async () => {
    setReplicationTarget.mockRejectedValueOnce(new Error('The remote target already exists'));
    const { replicationState } = await setup.apply(request);
    expect(replicationState).toEqual([
      { originBucket: 'one', targetBucket: 'dst1', errorString: 'The remote target already exists' },
      { originBucket: 'two', targetBucket: 'dst2', errorString: '' },
    ]);
  });

  it('reports a failure of the rule, and something that is not an Error as text', async () => {
    add.mockRejectedValueOnce(new Error('priority')).mockRejectedValueOnce('plain text');
    const { replicationState } = await setup.apply(request);
    expect(replicationState?.map((item) => item.errorString)).toEqual(['priority', 'plain text']);
  });

  it('takes a pair with missing names as empty names', async () => {
    const { replicationState } = await setup.apply({ ...request, bucketsRelation: [{}] });
    expect(replicationState).toEqual([{ originBucket: '', targetBucket: '', errorString: '' }]);
  });
});
