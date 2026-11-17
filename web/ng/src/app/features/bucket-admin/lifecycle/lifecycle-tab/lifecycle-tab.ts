import { ChangeDetectionStrategy, Component } from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { TabSection } from '../../common/tab-section/tab-section';

/**
 * Lifecycle (ILM) rules tab. STUB: swagger.yml of this deployment has no lifecycle or tier
 * operations (and the React console has no such tab either), so there is nothing to list,
 * add, edit or delete yet. Replace the body with a store and a table once the API exists.
 */
@Component({
  selector: 'app-bucket-lifecycle-tab',
  imports: [MatIcon, TabSection],
  templateUrl: './lifecycle-tab.html',
  styleUrl: './lifecycle-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LifecycleTab {
  protected readonly bucket = injectBucketName();
}
