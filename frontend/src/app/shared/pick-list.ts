import { ChangeDetectionStrategy, Component, computed, input, model, signal } from '@angular/core';
import { TranslatePipe } from '../core/i18n';

export interface Choice {
  value: string;
  label: string;
  /** One line under the label that says what the choice means. */
  description?: string;
}

let counter = 0;

/**
 * A list of choices the user ticks, with a filter once the list is long: for the permissions of a user, the groups they
 * belong to, the members of a group. It is a group of check boxes, so it works with the keyboard and with a screen reader.
 */
@Component({
  selector: 'app-pick-list',
  imports: [TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: block; }
    .box { border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--surface); }
    .filter { padding: var(--s2); border-bottom: 1px solid var(--line); }
    .list { max-height: 14rem; overflow-y: auto; padding: var(--s1); display: grid; }
    label.option { display: grid; grid-template-columns: auto 1fr; gap: 0 var(--s3); align-items: start; padding: var(--s2) var(--s2); border-radius: var(--r-xs, 4px); cursor: pointer; }
    label.option:hover { background: var(--surface-2); }
    label.option input { margin-top: 0.2rem; }
    .label { font-weight: 500; overflow-wrap: anywhere; }
    .desc { grid-column: 2; color: var(--text-2); font-size: var(--fs-sm); }
    .none { padding: var(--s3); color: var(--text-2); }
  `,
  template: `
    <div class="box" role="group" [attr.aria-label]="label()">
      @if (choices().length > 7) {
        <div class="filter">
          <input class="input" type="search" [attr.aria-label]="'common.search' | t" [placeholder]="'common.search' | t" [value]="query()" (input)="query.set($any($event.target).value)" />
        </div>
      }
      <div class="list">
        @for (choice of shown(); track choice.value) {
          <label class="option">
            <input type="checkbox" [id]="id + choice.value" [checked]="selected().includes(choice.value)" (change)="toggle(choice.value, $any($event.target).checked)" />
            <span class="label">{{ choice.label }}</span>
            @if (choice.description) {
              <span class="desc">{{ choice.description }}</span>
            }
          </label>
        } @empty {
          <p class="none">{{ empty() || ('common.none' | t) }}</p>
        }
      </div>
    </div>
  `,
})
export class PickList {
  readonly choices = input.required<Choice[]>();
  readonly selected = model<string[]>([]);
  readonly label = input('');
  readonly empty = input('');

  protected readonly id = `pick-${++counter}-`;
  protected readonly query = signal('');
  protected readonly shown = computed(() => {
    const query = this.query().trim().toLowerCase();
    return query ? this.choices().filter((choice) => `${choice.label} ${choice.value}`.toLowerCase().includes(query)) : this.choices();
  });

  protected toggle(value: string, on: boolean): void {
    const without = this.selected().filter((item) => item !== value);
    this.selected.set(on ? [...without, value] : without);
  }
}
