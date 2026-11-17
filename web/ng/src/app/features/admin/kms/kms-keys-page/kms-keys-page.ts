import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { DatePipe } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatTableModule } from '@angular/material/table';
import { RouterLink } from '@angular/router';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import { kmsCan } from '../../common/kms-access';
import { KmsKeysStore } from '../kms-keys.store';

/** KMS keys: list with a glob filter and a link to the create form. */
@Component({
  selector: 'app-kms-keys-page',
  imports: [
    DatePipe,
    ErrorBanner,
    FormsModule,
    LoadingState,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatTableModule,
    PageHeader,
    RouterLink,
  ],
  providers: [KmsKeysStore],
  templateUrl: './kms-keys-page.html',
  styleUrl: './kms-keys-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class KmsKeysPage {
  protected readonly store = inject(KmsKeysStore);
  protected readonly canList = kmsCan(ADMIN_SCOPES.kmsListKeys);
  protected readonly canCreate = kmsCan(ADMIN_SCOPES.kmsCreateKey);
  protected readonly pattern = signal('');
  protected readonly columns = ['name', 'createdBy', 'createdAt'];

  constructor() {
    this.search();
  }

  protected search(): void {
    if (this.canList()) {
      void this.store.load(this.pattern());
    }
  }
}
