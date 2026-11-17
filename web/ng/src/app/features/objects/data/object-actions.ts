import { Injectable, inject } from '@angular/core';
import { DeleteFile } from '../../../api/models/delete-file';
import { ObjectService } from '../../../api/services/object.service';
import { ObjectRow } from './object-row';

export interface DeleteOptions {
  /** Remove every version of the objects, not just the latest. */
  readonly allVersions: boolean;
  /** Bypass governance-mode retention (needs s3:BypassGovernanceRetention). */
  readonly bypass: boolean;
}

function toDeleteFile(row: ObjectRow): DeleteFile {
  return { path: row.key, versionID: row.versionId, recursive: row.folder };
}

/** Write operations of the object browser that are plain API calls. */
@Injectable({ providedIn: 'root' })
export class ObjectActions {
  private readonly objects = inject(ObjectService);

  /** One row uses DELETE /objects, several use POST /delete-objects (as the React console). */
  async deleteRows(
    bucket: string,
    rows: readonly ObjectRow[],
    options: DeleteOptions,
  ): Promise<void> {
    const [first] = rows;
    if (rows.length === 1 && first) {
      await this.objects.deleteObject({
        bucket_name: bucket,
        prefix: first.key,
        version_id: first.versionId || undefined,
        recursive: first.folder,
        all_versions: options.allVersions,
        bypass: options.bypass,
      });
      return;
    }
    await this.objects.deleteMultipleObjects({
      bucket_name: bucket,
      all_versions: options.allVersions,
      bypass: options.bypass,
      body: rows.map(toDeleteFile),
    });
  }
}
