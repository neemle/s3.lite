import { ChangeDetectionStrategy, Component, input } from '@angular/core';

/** Section title bar with an actions slot, used by every bucket admin tab. */
@Component({
  selector: 'app-bucket-admin-section',
  templateUrl: './tab-section.html',
  styleUrl: './tab-section.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TabSection {
  readonly title = input.required<string>();
  readonly subtitle = input('');
}
