import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MatError,
  MatFormField,
  MatHint,
  MatLabel,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsKeysStore } from '../kms-keys.store';

/** Create a cryptographic key in the connected KMS. */
@Component({
  selector: 'app-kms-add-key-page',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatError,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    RouterLink,
  ],
  providers: [KmsKeysStore],
  templateUrl: './kms-add-key-page.html',
  styleUrl: './kms-add-key-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsAddKeyPage {
  private readonly store = inject(KmsKeysStore);
  private readonly notify = inject(NotificationService);
  private readonly router = inject(Router);

  protected readonly canCreate = kmsCan(ADMIN_SCOPES.kmsCreateKey);
  protected readonly name = signal('');
  protected readonly saving = signal(false);
  protected readonly hasSpace = computed(() => this.name().includes(' '));
  protected readonly valid = computed(
    () => this.name().trim() !== '' && !this.hasSpace(),
  );

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving() || !this.canCreate()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.create(this.name());
      this.notify.info(`Key ${this.name()} created`);
      await this.router.navigateByUrl('/kms/keys');
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
