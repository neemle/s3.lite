// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import { RuleIds } from './rule-ids';

describe('RuleIds', () => {
  it('makes ids of twenty characters of base 32, and a different one each time', () => {
    const ids = TestBed.inject(RuleIds);
    const first = ids.next();
    expect(first).toMatch(/^[0-9a-v]{20}$/);
    expect(ids.next()).not.toBe(first);
  });
});
