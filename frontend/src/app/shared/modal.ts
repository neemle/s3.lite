import { ChangeDetectionStrategy, Component, ElementRef, effect, input, output, viewChild } from '@angular/core';

let counter = 0;

/**
 * A window over the page, on the native `<dialog>` element: it traps the focus, closes with Escape and is announced to
 * screen readers with its title. The content goes in the body; buttons go in an element with the `footer` attribute.
 *
 *   <app-modal [open]="open()" title="..." (closed)="open.set(false)">
 *     ...
 *     <ng-container footer> <button>…</button> </ng-container>
 *   </app-modal>
 */
@Component({
  selector: 'app-modal',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <dialog #dialog class="dlg" [class.wide]="wide()" [attr.aria-labelledby]="titleId" (cancel)="escape($event)" (click)="backdrop($event)">
      <div class="dlg-head">
        <h2 [id]="titleId">{{ title() }}</h2>
        @if (description()) {
          <p>{{ description() }}</p>
        }
      </div>
      <div class="dlg-body"><ng-content /></div>
      <div class="dlg-foot"><ng-content select="[footer]" /></div>
    </dialog>
  `,
})
export class Modal {
  readonly open = input.required<boolean>();
  readonly title = input.required<string>();
  readonly description = input('');
  readonly wide = input(false);
  /** The user closed the window: Escape, or a click outside of it. */
  readonly closed = output<void>();

  protected readonly titleId = `modal-title-${++counter}`;
  private readonly dialog = viewChild.required<ElementRef<HTMLDialogElement>>('dialog');

  constructor() {
    effect(() => {
      const element = this.dialog().nativeElement;
      if (this.open() && !element.open) {
        if (typeof element.showModal === 'function') {
          element.showModal();
        } else {
          element.setAttribute('open', '');
        }
      } else if (!this.open() && element.open) {
        if (typeof element.close === 'function') {
          element.close();
        } else {
          element.removeAttribute('open');
        }
      }
    });
  }

  protected escape(event: Event): void {
    event.preventDefault();
    this.closed.emit();
  }

  protected backdrop(event: MouseEvent): void {
    // A click on the backdrop lands on the dialog element itself, not on something inside it.
    if (event.target === this.dialog().nativeElement) {
      this.closed.emit();
    }
  }
}
