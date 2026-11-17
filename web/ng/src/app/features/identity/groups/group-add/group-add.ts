import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { PickerList } from '../../common/picker-list/picker-list';
import { IdentityPermissions } from '../../identity-permissions';
import { GroupListStore } from '../../state/group-list.store';
import { IdentityDirectory } from '../../state/identity-directory';

/** `/identity/groups/add`: create a group with its initial members. */
@Component({
  selector: 'app-group-add',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatProgressBar,
    PageHeader,
    PickerList,
    RouterLink,
  ],
  templateUrl: './group-add.html',
  styleUrl: './group-add.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class GroupAdd {
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly store = inject(GroupListStore);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly loadUsers = () => this.directory.userNames();
  protected readonly name = signal('');
  protected readonly members = signal<readonly string[]>([]);
  protected readonly saving = signal(false);
  protected readonly valid = computed(() => this.name().trim() !== '');

  protected clear(): void {
    this.name.set('');
    this.members.set([]);
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.add(this.name().trim(), this.members());
      this.notify.info(`Group ${this.name().trim()} created`);
      await this.router.navigate(['/identity/groups']);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
