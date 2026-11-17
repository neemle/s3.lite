import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { metadataText } from '../logic/format';
import { ObjectMetadata } from '../object-details.types';

interface MetadataEntry {
  readonly name: string;
  readonly value: string;
}

/** System headers and user metadata of the shown version (React: ObjectMetaData). */
@Component({
  selector: 'app-object-metadata',
  templateUrl: './object-metadata.html',
  styleUrl: './object-metadata.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectMetadataList {
  readonly metadata = input.required<ObjectMetadata>();
  readonly loading = input(false);

  protected readonly entries = computed<MetadataEntry[]>(() =>
    Object.entries(this.metadata())
      .map(([name, value]) => ({ name, value: metadataText(value) }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
}
