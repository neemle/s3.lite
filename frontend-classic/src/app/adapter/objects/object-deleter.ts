// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { DeleteFailure, DeleteTarget } from '../s3-xml/delete-objects-xml';
import { S3ObjectApi } from '../signing/s3-object-api';
import { ApiError } from '../signing/signed-http';
import { ObjectLister } from './object-lister';

/** One thing the user asked to delete. */
export interface DeleteSpec {
  /** The key of an object, or a prefix that ends in a slash when `recursive`. */
  key: string;
  versionId?: string;
  /** Everything below the prefix. */
  recursive: boolean;
}

export interface DeleteOptions {
  /** Delete every version of the objects, not only the current one. */
  allVersions: boolean;
  /** Delete only the versions that are not the current one. */
  nonCurrentOnly: boolean;
  /** Bypass a governance retention. */
  bypass: boolean;
}

/** DeleteObjects takes at most this many keys. */
const BATCH_SIZE = 1000;

/** Deletes objects, versions and folders: finds what is meant, then sends it in batches. */
@Injectable({ providedIn: 'root' })
export class ObjectDeleter {
  private readonly objects = inject(S3ObjectApi);
  private readonly lister = inject(ObjectLister);

  /** Deletes everything the specs mean; the ones the server refuses are reported together in one error. */
  async remove(bucket: string, specs: readonly DeleteSpec[], options: DeleteOptions): Promise<void> {
    const targets = (await Promise.all(specs.map((spec) => this.targetsOf(bucket, spec, options)))).flat();
    const failures: DeleteFailure[] = [];
    for (let start = 0; start < targets.length; start += BATCH_SIZE) {
      failures.push(...(await this.objects.removeMany(bucket, targets.slice(start, start + BATCH_SIZE), options.bypass)));
    }
    const [first] = failures;
    if (first) {
      const more = failures.length > 1 ? ` (and ${failures.length - 1} more)` : '';
      throw new ApiError(first.code === 'AccessDenied' ? 403 : 400, `${first.key}: ${first.message}${more}`, first.code);
    }
  }

  private async targetsOf(bucket: string, spec: DeleteSpec, options: DeleteOptions): Promise<DeleteTarget[]> {
    if (spec.versionId) {
      return [{ key: spec.key, versionId: spec.versionId }];
    }
    const versions = options.allVersions || options.nonCurrentOnly;
    if (!spec.recursive && !versions) {
      return [{ key: spec.key }];
    }
    const { objects } = await this.lister.all(bucket, { prefix: spec.key, versions, folders: false });
    return objects
      .filter((entry) => (spec.recursive || entry.key === spec.key) && !(options.nonCurrentOnly && entry.latest))
      .map((entry) => (versions ? { key: entry.key, versionId: entry.versionId } : { key: entry.key }));
  }
}
