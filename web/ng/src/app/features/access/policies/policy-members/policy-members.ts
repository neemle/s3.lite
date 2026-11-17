import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  signal,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import {
  MatCell,
  MatCellDef,
  MatColumnDef,
  MatHeaderCell,
  MatHeaderCellDef,
  MatHeaderRow,
  MatHeaderRowDef,
  MatRow,
  MatRowDef,
  MatTable,
} from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { SearchField } from '../../common/search-field/search-field';

/** Users or groups the policy is attached to; names link to their details when viewable. */
@Component({
  selector: 'app-policy-members',
  imports: [
    ErrorBanner,
    MatCell,
    MatCellDef,
    MatColumnDef,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatIconButton,
    MatRow,
    MatRowDef,
    MatTable,
    MatTooltip,
    RouterLink,
    SearchField,
  ],
  templateUrl: './policy-members.html',
  styleUrl: './policy-members.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyMembers {
  /** Singular noun shown in headings and empty states, for example `user`. */
  readonly kind = input.required<string>();
  readonly names = input.required<readonly string[]>();
  /** Absolute route of the details page, without the trailing name. */
  readonly linkBase = input.required<string>();
  readonly canView = input(false);
  readonly canList = input(true);
  readonly failure = input('');

  protected readonly columns = ['name', 'actions'];
  protected readonly term = signal('');
  protected readonly visible = computed(() => {
    const needle = this.term().trim().toLowerCase();
    return this.names().filter((n) => n.toLowerCase().includes(needle));
  });
  protected readonly emptyText = computed(() =>
    this.term()
      ? 'Nothing matches the search.'
      : `The policy is not attached to any ${this.kind()}.`,
  );
}
