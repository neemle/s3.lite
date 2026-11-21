import { ChangeDetectionStrategy, Component, computed, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { Modal } from './modal';

/** Shows the question the console is asking (see DialogService). One host sits in the root of the application. */
@Component({
  selector: 'app-dialog-host',
  imports: [FormsModule, Modal, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @if (request(); as ask) {
      <app-modal [open]="true" [title]="ask.title" [description]="ask.message ?? ''" (closed)="cancel()">
        @if (ask.kind === 'prompt') {
          <form id="dialog-form" class="field" (ngSubmit)="accept()">
            <label for="dialog-input">{{ ask.label }}</label>
            <input id="dialog-input" name="value" class="input" autocomplete="off" [placeholder]="ask.placeholder ?? ''" [ngModel]="text()" (ngModelChange)="text.set($event)" [attr.aria-invalid]="problem() ? 'true' : null" />
            @if (problem()) {
              <span class="error" role="alert">{{ problem() }}</span>
            } @else if (ask.hint) {
              <span class="hint">{{ ask.hint }}</span>
            }
          </form>
        } @else if (ask.typeToConfirm) {
          <form id="dialog-form" class="field" (ngSubmit)="accept()">
            <label for="dialog-confirm">{{ ask.typeToConfirmLabel ?? ('common.typeToConfirm' | t: { text: ask.typeToConfirm }) }}</label>
            <input id="dialog-confirm" name="confirmation" class="input mono" autocomplete="off" [ngModel]="text()" (ngModelChange)="text.set($event)" />
          </form>
        }
        <ng-container footer>
          <button type="button" class="btn" (click)="cancel()">{{ ask.cancel }}</button>
          <button type="submit" form="dialog-form" class="btn" [class.primary]="!danger()" [class.danger]="danger()" [class.solid]="danger()" [disabled]="!allowed()" (click)="submitWithoutForm($event)">{{ ask.confirm }}</button>
        </ng-container>
      </app-modal>
    }
  `,
})
export class DialogHost {
  private readonly dialogs = inject(DialogService);
  private readonly i18n = inject(I18n);

  protected readonly text = signal('');
  protected readonly request = computed(() => this.dialogs.current());
  protected readonly danger = computed(() => {
    const ask = this.request();
    return ask?.kind === 'confirm' && !!ask.danger;
  });
  protected readonly problem = computed(() => {
    const ask = this.request();
    return ask?.kind === 'prompt' && ask.validate && this.text() !== '' ? ask.validate(this.text().trim()) : null;
  });
  protected readonly allowed = computed(() => {
    const ask = this.request();
    if (!ask) {
      return false;
    }
    if (ask.kind === 'prompt') {
      return this.text().trim() !== '' && !(ask.validate && ask.validate(this.text().trim()));
    }
    return !ask.typeToConfirm || this.text().trim() === ask.typeToConfirm;
  });

  constructor() {
    // Each question starts with its own text: the initial value of a prompt, an empty confirmation.
    effect(() => {
      const ask = this.request();
      this.text.set(ask?.kind === 'prompt' ? (ask.initial ?? '') : '');
    });
  }

  protected accept(): void {
    const ask = this.request();
    if (!ask || !this.allowed()) {
      return;
    }
    this.dialogs.settle(ask.kind === 'prompt' ? this.text().trim() : true);
  }

  /** A question with no form (a plain confirmation) answers on the click. */
  protected submitWithoutForm(event: Event): void {
    const ask = this.request();
    if (ask && ask.kind === 'confirm' && !ask.typeToConfirm) {
      event.preventDefault();
      this.accept();
    }
  }

  protected cancel(): void {
    this.dialogs.settle(this.request()?.kind === 'prompt' ? null : false);
  }

  /** Kept for the templates of tests: the language is part of what the host shows. */
  protected readonly language = computed(() => this.i18n.lang());
}
