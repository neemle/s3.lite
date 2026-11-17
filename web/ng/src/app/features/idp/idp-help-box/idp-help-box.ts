import { ChangeDetectionStrategy, Component, input } from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import { IdpHelp } from '../data/idp-help';

/** Side note with the provider explanation and a link to the documentation. */
@Component({
  selector: 'app-idp-help-box',
  imports: [MatIcon],
  templateUrl: './idp-help-box.html',
  styleUrl: './idp-help-box.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpHelpBox {
  readonly help = input.required<IdpHelp>();
}
