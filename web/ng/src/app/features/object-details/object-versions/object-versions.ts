import {
  ChangeDetectionStrategy,
  Component,
  input,
  output,
} from '@angular/core';
import { BucketObject } from '../../../api/models/bucket-object';
import { ObjectCapabilities } from '../logic/object-capabilities';
import {
  ObjectVersionItem,
  VersionEvent,
} from '../object-version-item/object-version-item';

/** Every version of the object, newest first; rows report what the user asked for. */
@Component({
  selector: 'app-object-versions',
  imports: [ObjectVersionItem],
  templateUrl: './object-versions.html',
  styleUrl: './object-versions.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectVersions {
  readonly versions = input.required<readonly BucketObject[]>();
  readonly caps = input.required<ObjectCapabilities>();
  /** Version id shown in the panel; empty means the latest one. */
  readonly selectedId = input('');
  readonly acted = output<VersionEvent>();

  protected isSelected(version: BucketObject): boolean {
    const id = this.selectedId();
    return id ? version.version_id === id : !!version.is_latest;
  }
}
