import { ChangeDetectionStrategy, Component, input } from '@angular/core';
import { MatIcon } from '@angular/material/icon';

/** "Missing integration" panel (React `MissingIntegration`): the backend feature is not set up. */
@Component({
  selector: 'app-unavailable-state',
  imports: [MatIcon],
  templateUrl: './unavailable-state.html',
  styleUrl: './unavailable-state.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UnavailableState {
  readonly title = input.required<string>();
  readonly message = input.required<string>();
  readonly icon = input('info');
}
