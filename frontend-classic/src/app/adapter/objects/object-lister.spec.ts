// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { firstValueFrom, take, toArray } from 'rxjs';
import { describe, expect, it, vi } from 'vitest';
import { ListingPage } from '../s3-xml/listing-xml';
import { PAGE_SIZE, S3Api } from '../signing/s3-api';
import { listed } from '../testing/listed-object';
import { ObjectLister } from './object-lister';
import { ObjectPager } from './object-pager';

function pages(...all: ListingPage[]): { list: ReturnType<typeof vi.fn> } {
  const list = vi.fn();
  all.forEach((page) => list.mockResolvedValueOnce(page));
  TestBed.resetTestingModule();
  TestBed.configureTestingModule({ providers: [{ provide: S3Api, useValue: { list } }] });
  return { list };
}

describe('ObjectLister', () => {
  it('reads the pages one after another and joins them', async () => {
    const { list } = pages({ folders: ['a/'], objects: [listed('x')], next: { 'continuation-token': 't1' } }, { folders: ['b/'], objects: [listed('y')] });
    const all = await TestBed.inject(ObjectLister).all('bucket', { prefix: 'p/', versions: false, folders: true });
    expect(all).toEqual({ folders: ['a/', 'b/'], objects: [listed('x'), listed('y')] });
    expect(list.mock.calls).toEqual([
      ['bucket', { prefix: 'p/', versions: false, folders: true, cursor: undefined, limit: PAGE_SIZE }],
      ['bucket', { prefix: 'p/', versions: false, folders: true, cursor: { 'continuation-token': 't1' }, limit: PAGE_SIZE }],
    ]);
  });
});

describe('ObjectPager', () => {
  it('emits every page as it arrives and completes after the last', async () => {
    const first: ListingPage = { folders: [], objects: [listed('x')], next: { 'continuation-token': 't' } };
    const second: ListingPage = { folders: ['d/'], objects: [] };
    const { list } = pages(first, second);
    expect(await firstValueFrom(TestBed.inject(ObjectPager).pages('bucket', 'p/').pipe(toArray()))).toEqual([first, second]);
    expect(list.mock.calls[0]).toEqual(['bucket', { prefix: 'p/', versions: false, folders: true, cursor: undefined, limit: PAGE_SIZE }]);
  });

  it('stops asking for pages when nobody listens any more', async () => {
    const { list } = pages({ folders: [], objects: [], next: { 'continuation-token': 't' } }, { folders: [], objects: [] });
    await firstValueFrom(TestBed.inject(ObjectPager).pages('bucket', '').pipe(take(1)));
    await Promise.resolve();
    expect(list).toHaveBeenCalledTimes(1);
  });

  it('passes a failure on', async () => {
    pages();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({ providers: [{ provide: S3Api, useValue: { list: () => Promise.reject(new Error('denied')) } }] });
    await expect(firstValueFrom(TestBed.inject(ObjectPager).pages('bucket', ''))).rejects.toThrow('denied');
  });
});
