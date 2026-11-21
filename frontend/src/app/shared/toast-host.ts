import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Icon } from './icon';

/** Shows the messages of the ToastService in the corner of the page. One host sits in the root of the application. */
@Component({
  selector: 'app-toast-host',
  imports: [Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="toasts" aria-live="polite">
      @for (toast of toasts.toasts(); track toast.id) {
        <div class="toast" [class]="toast.kind" [attr.role]="toast.kind === 'error' ? 'alert' : 'status'">
          <app-icon [name]="toast.kind === 'error' ? 'alert' : toast.kind === 'success' ? 'check-circle' : 'info'" [size]="18" />
          <span class="grow">{{ toast.text }}</span>
          <button type="button" class="btn ghost icon sm" [attr.aria-label]="'common.close' | t" (click)="toasts.dismiss(toast.id)"><app-icon name="x" [size]="14" /></button>
        </div>
      }
    </div>
  `,
})
export class ToastHost {
  protected readonly toasts = inject(ToastService);
  protected readonly i18n = inject(I18n);
}
