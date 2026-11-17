import {
  ChangeDetectionStrategy,
  Component,
  input,
  model,
} from '@angular/core';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';

/** Search box bound to a string model; typing updates `term` on every keystroke. */
@Component({
  selector: 'app-access-search-field',
  imports: [MatFormField, MatIcon, MatInput, MatLabel, MatPrefix],
  templateUrl: './search-field.html',
  styleUrl: './search-field.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SearchField {
  readonly label = input('Search');
  readonly term = model('');

  protected update(event: Event): void {
    this.term.set((event.target as HTMLInputElement).value);
  }
}
