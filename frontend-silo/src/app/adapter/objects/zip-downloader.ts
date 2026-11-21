// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { downloadZip } from 'client-zip';
import { S3ObjectApi } from '../signing/s3-object-api';
import { ObjectLister } from './object-lister';

/** One file of the archive: the object to read and the name it gets inside. */
interface ZipEntry {
  key: string;
  name: string;
}

/** The part of a key up to and with the last slash that is not the final one: `a/b/c.txt` is `a/b/`, `a/b/` is `a/`. */
function parentOf(key: string): string {
  const trimmed = key.endsWith('/') ? key.slice(0, -1) : key;
  return trimmed.slice(0, trimmed.lastIndexOf('/') + 1);
}

/** Packs objects and folders into one zip archive in the browser: each object is read with a signed request as the archive is written (the date of the file comes from the answer). */
@Injectable({ providedIn: 'root' })
export class ZipDownloader {
  private readonly objects = inject(S3ObjectApi);
  private readonly lister = inject(ObjectLister);

  /** The archive of the keys; a key that ends in a slash stands for the folder and everything below it. */
  async zip(bucket: string, keys: readonly string[]): Promise<Blob> {
    const entries = (await Promise.all(keys.map((key) => this.entriesOf(bucket, key)))).flat();
    const files = async function* (objects: S3ObjectApi): AsyncGenerator<{ name: string; input: Response }> {
      for (const entry of entries) {
        yield { name: entry.name, input: await objects.read(bucket, entry.key) };
      }
    };
    return downloadZip(files(this.objects)).blob();
  }

  private async entriesOf(bucket: string, key: string): Promise<ZipEntry[]> {
    const parent = parentOf(key);
    if (!key.endsWith('/')) {
      return [{ key, name: key.slice(parent.length) }];
    }
    const { objects } = await this.lister.all(bucket, { prefix: key, versions: false, folders: false });
    return objects.filter((entry) => !entry.key.endsWith('/')).map((entry) => ({ key: entry.key, name: entry.key.slice(parent.length) }));
  }
}
