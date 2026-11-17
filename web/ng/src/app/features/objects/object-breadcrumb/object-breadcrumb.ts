import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { RouterLink } from '@angular/router';
import { breadcrumbs } from '../data/object-path';

/** Bucket / folder / subfolder trail; each crumb sets the `prefix` query parameter. */
@Component({
  selector: 'app-object-breadcrumb',
  imports: [RouterLink, MatIcon],
  templateUrl: './object-breadcrumb.html',
  styleUrl: './object-breadcrumb.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ObjectBreadcrumb {
  readonly bucket = input.required<string>();
  readonly prefix = input('');

  protected readonly crumbs = computed(() => breadcrumbs(this.prefix()));
  protected readonly atRoot = computed(() => this.crumbs().length === 0);
}
