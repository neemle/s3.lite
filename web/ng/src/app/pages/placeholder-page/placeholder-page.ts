import { ChangeDetectionStrategy, Component, input } from '@angular/core';
import { PageHeader } from '../../shared/page-header/page-header';

/** Stand-in for screens delivered by later slices; the route's `title` is bound as input. */
@Component({
  selector: 'app-placeholder-page',
  imports: [PageHeader],
  templateUrl: './placeholder-page.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PlaceholderPage {
  readonly title = input('');
}
