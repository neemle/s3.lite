// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { describe, expect, it } from 'vitest';
import legalHold from '../fixtures/s3/legal-hold.json';
import retention from '../fixtures/s3/retention.json';
import tagging from '../fixtures/s3/tagging.json';
import taggingNone from '../fixtures/s3/tagging-none.json';
import { LegalHoldXml, RetentionXml, TaggingXml } from './object-config-xml';

describe('RetentionXml', () => {
  it('builds a retention, and an empty document that clears it', () => {
    expect(RetentionXml.build({ mode: 'GOVERNANCE', until: '2027-03-04T05:06:07.000Z' })).toBe(
      '<Retention xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Mode>GOVERNANCE</Mode><RetainUntilDate>2027-03-04T05:06:07.000Z</RetainUntilDate></Retention>',
    );
    expect(RetentionXml.build()).toBe('<Retention xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></Retention>');
  });

  it('reads the recorded answer and tells compliance from everything else', () => {
    expect(RetentionXml.parse(retention.body)).toEqual({ mode: 'GOVERNANCE', until: '2027-03-04T05:06:07.000Z' });
    expect(RetentionXml.parse('<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>x</RetainUntilDate></Retention>').mode).toBe('COMPLIANCE');
  });
});

describe('LegalHoldXml', () => {
  it('builds on and off and reads the recorded answer', () => {
    expect(LegalHoldXml.build(true)).toContain('<Status>ON</Status>');
    expect(LegalHoldXml.build(false)).toContain('<Status>OFF</Status>');
    expect(LegalHoldXml.parse(legalHold.body)).toBe('ON');
    expect(LegalHoldXml.parse('<LegalHold><Status>OFF</Status></LegalHold>')).toBe('OFF');
  });
});

describe('TaggingXml', () => {
  it('builds the tag set with escaped text', () => {
    expect(TaggingXml.build({ 'a&b': 'x<y' })).toBe('<Tagging xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><TagSet><Tag><Key>a&amp;b</Key><Value>x&lt;y</Value></Tag></TagSet></Tagging>');
  });

  it('reads recorded tag sets, also an empty one and a document without a tag set', () => {
    expect(TaggingXml.parse(tagging.body)).toEqual({ env: 'prod', team: 'blue' });
    expect(TaggingXml.parse(taggingNone.body)).toEqual({});
    expect(TaggingXml.parse('<Tagging/>')).toEqual({});
  });
});
