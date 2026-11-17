import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  input,
  model,
  signal,
} from '@angular/core';
import { MatCheckbox } from '@angular/material/checkbox';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { toApiFailure } from '../../../../core/http/api-failure';
import { filterNames, sortNames } from '../names';

/** Searchable multi-select list over names fetched by `load` (groups, policies or users). */
@Component({
  selector: 'app-identity-picker',
  imports: [
    MatCheckbox,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatPrefix,
    MatProgressBar,
  ],
  templateUrl: './picker-list.html',
  styleUrl: './picker-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PickerList implements OnInit {
  readonly label = input.required<string>();
  readonly emptyText = input('Nothing available.');
  readonly load = input.required<() => Promise<readonly string[]>>();
  readonly selected = model<readonly string[]>([]);

  protected readonly items = signal<readonly string[]>([]);
  protected readonly loading = signal(true);
  protected readonly error = signal<string | null>(null);
  protected readonly term = signal('');
  protected readonly visible = computed(() =>
    filterNames(this.items(), this.term()),
  );

  async ngOnInit(): Promise<void> {
    try {
      this.items.set(sortNames(await this.load()()));
    } catch (failure) {
      this.error.set(toApiFailure(failure).message);
    } finally {
      this.loading.set(false);
    }
  }

  protected search(event: Event): void {
    this.term.set((event.target as HTMLInputElement).value);
  }

  protected isSelected(item: string): boolean {
    return this.selected().includes(item);
  }

  protected toggle(item: string, checked: boolean): void {
    const rest = this.selected().filter((s) => s !== item);
    this.selected.set(checked ? [...rest, item] : rest);
  }
}
