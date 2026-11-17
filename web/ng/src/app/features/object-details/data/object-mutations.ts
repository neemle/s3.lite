import { Injectable, inject } from '@angular/core';
import { ApiConfiguration } from '../../../api/api-configuration';
import { ObjectRetentionMode } from '../../../api/models/object-retention-mode';
import { BucketService } from '../../../api/services/bucket.service';
import { ObjectService } from '../../../api/services/object.service';
import { NotificationService } from '../../../core/layout/notification.service';
import { ObjectRef } from '../object-details.types';

export interface DeleteOptions {
  readonly allVersions: boolean;
  readonly bypassGovernance: boolean;
}

/** Version param the object endpoints require; unversioned objects send an empty string. */
function version(ref: ObjectRef): string {
  return ref.versionId;
}

/**
 * Write operations on one object. Failures are shown as a toast and reported as `false`
 * (or `undefined` for value-returning calls), so dialogs only branch on the outcome.
 */
@Injectable({ providedIn: 'root' })
export class ObjectMutations {
  private readonly objects = inject(ObjectService);
  private readonly buckets = inject(BucketService);
  private readonly notify = inject(NotificationService);
  private readonly config = inject(ApiConfiguration);

  setTags(ref: ObjectRef, tags: Record<string, string>): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body: { tags },
    };
    return this.attempt(() => this.objects.putObjectTags(params));
  }

  setLegalHold(ref: ObjectRef, enabled: boolean): Promise<boolean> {
    const status = enabled ? 'enabled' : 'disabled';
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body: { status },
    } as const;
    return this.attempt(() => this.objects.putObjectLegalHold(params));
  }

  setRetention(
    ref: ObjectRef,
    mode: ObjectRetentionMode,
    expires: string,
  ): Promise<boolean> {
    const body = { mode, expires };
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
      body,
    };
    return this.attempt(() => this.objects.putObjectRetention(params));
  }

  clearRetention(ref: ObjectRef): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
    };
    return this.attempt(() => this.objects.deleteObjectRetention(params));
  }

  restoreVersion(ref: ObjectRef): Promise<boolean> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: version(ref),
    };
    return this.attempt(() => this.objects.putObjectRestore(params));
  }

  /** A specific version is deleted by id; otherwise the object (optionally with every version). */
  deleteObject(ref: ObjectRef, options: DeleteOptions): Promise<boolean> {
    const base = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      bypass: options.bypassGovernance,
    };
    const params = ref.versionId
      ? { ...base, version_id: ref.versionId }
      : {
          ...base,
          recursive: ref.key.endsWith('/'),
          all_versions: options.allVersions,
        };
    return this.attempt(() => this.objects.deleteObject(params));
  }

  /** Presigned URL valid for `seconds`; undefined when the call failed. */
  async share(ref: ObjectRef, seconds: number): Promise<string | undefined> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: ref.versionId || 'null',
      expires: `${seconds}s`,
    };
    return this.value(() => this.objects.shareObject(params));
  }

  /** Longest share link validity the server allows, in seconds. */
  async maxShareSeconds(): Promise<number | undefined> {
    const response = await this.value(() => this.buckets.getMaxShareLinkExp());
    return response?.exp;
  }

  /** Object content for the preview dialog (served inline). */
  fetchContent(ref: ObjectRef): Promise<Blob | undefined> {
    const params = {
      bucket_name: ref.bucket,
      prefix: ref.key,
      version_id: ref.versionId || undefined,
      preview: true,
    };
    return this.value(() => this.objects.downloadObject(params));
  }

  /** Browser-handled download URL, so large objects stream to disk instead of into memory. */
  downloadUrl(ref: ObjectRef): string {
    const path = ObjectService.DownloadObjectPath.replace(
      '{bucket_name}',
      encodeURIComponent(ref.bucket),
    );
    const query = new URLSearchParams({ prefix: ref.key });
    if (ref.versionId) {
      query.set('version_id', ref.versionId);
    }
    return `${this.config.rootUrl}${path}?${query.toString()}`;
  }

  private async attempt(call: () => Promise<unknown>): Promise<boolean> {
    try {
      await call();
      return true;
    } catch (error) {
      this.notify.error(error);
      return false;
    }
  }

  private async value<T>(call: () => Promise<T>): Promise<T | undefined> {
    try {
      return await call();
    } catch (error) {
      this.notify.error(error);
      return undefined;
    }
  }
}
