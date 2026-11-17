import { ChangeDetectionStrategy, Component } from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { RouterLink } from '@angular/router';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { TARGETS, TargetCategory, TargetDef } from '../event-target-catalog';

interface TargetGroup {
  readonly title: string;
  readonly targets: readonly TargetDef[];
}

const GROUP_TITLES: Readonly<Record<TargetCategory, string>> = {
  database: 'Databases',
  queue: 'Queues',
  functions: 'Functions',
};

function groupTargets(): TargetGroup[] {
  const categories = Object.keys(GROUP_TITLES) as TargetCategory[];
  return categories.map((category) => ({
    title: GROUP_TITLES[category],
    targets: TARGETS.filter((target) => target.category === category),
  }));
}

/** Choose the notification target type to configure. */
@Component({
  selector: 'app-target-type-selector',
  imports: [MatButton, MatIcon, PageHeader, RouterLink],
  templateUrl: './target-type-selector.html',
  styleUrl: './target-type-selector.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TargetTypeSelector {
  protected readonly groups = groupTargets();
}
