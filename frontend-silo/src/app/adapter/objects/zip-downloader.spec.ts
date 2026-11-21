// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { TestBed } from '@angular/core/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { S3ObjectApi } from '../signing/s3-object-api';
import { listed } from '../testing/listed-object';
import { ObjectLister } from './object-lister';
import { ZipDownloader } from './zip-downloader';

/** The names in the central directory of a zip archive, and the text of its stored files. */
async function entriesOf(zip: Blob): Promise<{ names: string[]; text: string }> {
  const bytes = new Uint8Array(await zip.arrayBuffer());
  const names: string[] = [];
  for (let at = 0; at < bytes.length - 46; at++) {
    if (bytes[at] === 0x50 && bytes[at + 1] === 0x4b && bytes[at + 2] === 1 && bytes[at + 3] === 2) {
      const length = bytes[at + 28] | (bytes[at + 29] << 8);
      names.push(new TextDecoder().decode(bytes.subarray(at + 46, at + 46 + length)));
    }
  }
  return { names, text: new TextDecoder().decode(bytes) };
}

describe('ZipDownloader', () => {
  const read = vi.fn();
  const all = vi.fn();
  let downloader: ZipDownloader;

  beforeEach(() => {
    read.mockReset().mockImplementation((_bucket: string, key: string) => Promise.resolve(new Response(`content of ${key}`)));
    all.mockReset();
    TestBed.resetTestingModule();
    TestBed.configureTestingModule({
      providers: [
        { provide: S3ObjectApi, useValue: { read } },
        { provide: ObjectLister, useValue: { all } },
      ],
    });
    downloader = TestBed.inject(ZipDownloader);
  });

  it('packs single objects under their own names, without their folders', async () => {
    const { names, text } = await entriesOf(await downloader.zip('b', ['a.txt', 'dir/b.txt']));
    expect(names).toEqual(['a.txt', 'b.txt']);
    expect(text).toContain('content of dir/b.txt');
    expect(all).not.toHaveBeenCalled();
  });

  it('packs a folder with everything below it, under the name of the folder, and leaves out the folder markers', async () => {
    all.mockResolvedValue({ folders: [], objects: [listed('photos/2024/'), listed('photos/2024/x.png'), listed('photos/2024/sub/y.png')] });
    const { names } = await entriesOf(await downloader.zip('b', ['photos/2024/']));
    expect(all).toHaveBeenCalledExactlyOnceWith('b', { prefix: 'photos/2024/', versions: false, folders: false });
    expect(names).toEqual(['2024/x.png', '2024/sub/y.png']);
  });

  it('reads the objects one by one as the archive is written', async () => {
    await downloader.zip('b', ['a', 'c']);
    expect(read.mock.calls.map((call) => call[1])).toEqual(['a', 'c']);
  });

  it('fails when an object cannot be read', async () => {
    read.mockRejectedValue(new Error('denied'));
    await expect(downloader.zip('b', ['a'])).rejects.toThrow('denied');
  });
});
