import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { MatChip, MatChipSet } from '@angular/material/chips';
import { BucketObject } from '../../../api/models/bucket-object';
import {
  formatDate,
  hasRealVersion,
  isLegalHoldOn,
  niceBytes,
  timeAgo,
} from '../logic/format';
import { ObjectCapabilities } from '../logic/object-capabilities';

/** Read-only facts about the shown object version (React: the "Object Info" block). */
@Component({
  selector: 'app-object-summary',
  imports: [MatChip, MatChipSet],
  templateUrl: './object-summary.html',
  styleUrl: './object-summary.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectSummary {
  readonly object = input.required<BucketObject>();
  readonly caps = input.required<ObjectCapabilities>();
  readonly versionCount = input(0);
  readonly totalSize = input(0);
  readonly versionSpecific = input(false);

  protected readonly size = computed(() => niceBytes(this.object().size));
  protected readonly totalText = computed(() => niceBytes(this.totalSize()));
  protected readonly modified = computed(() =>
    timeAgo(this.object().last_modified),
  );
  protected readonly modifiedAt = computed(() =>
    formatDate(this.object().last_modified),
  );
  protected readonly tags = computed(() =>
    Object.entries(this.object().tags ?? {}),
  );
  protected readonly legalHold = computed(() =>
    isLegalHoldOn(this.object().legal_hold_status),
  );
  protected readonly retention = computed(
    () => this.object().retention_mode?.toLowerCase() || 'none',
  );
  protected readonly retainUntil = computed(() =>
    formatDate(this.object().retention_until_date),
  );
  protected readonly versioned = computed(() =>
    hasRealVersion(this.object().version_id),
  );
}
