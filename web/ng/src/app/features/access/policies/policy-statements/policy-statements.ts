import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  signal,
} from '@angular/core';
import { SearchField } from '../../common/search-field/search-field';
import { filterStatements, parseStatements } from './statements';

/** Read-only summary of the statements of a policy document, with a search filter. */
@Component({
  selector: 'app-policy-statements',
  imports: [SearchField],
  templateUrl: './policy-statements.html',
  styleUrl: './policy-statements.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyStatements {
  readonly policy = input('');

  protected readonly term = signal('');
  private readonly statements = computed(() => parseStatements(this.policy()));
  protected readonly visible = computed(() =>
    filterStatements(this.statements(), this.term()),
  );
  protected readonly total = computed(() => this.statements().length);
  protected readonly emptyText = computed(() =>
    this.term()
      ? 'No statement matches the search.'
      : 'The policy has no statements.',
  );
}
