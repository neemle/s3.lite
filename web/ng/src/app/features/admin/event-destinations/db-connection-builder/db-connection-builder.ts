import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  input,
  model,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import {
  DbConnection,
  EMPTY_CONNECTION,
  composeConnection,
} from '../db-connection';

interface PartInput {
  readonly key: keyof DbConnection;
  readonly label: string;
  readonly secret?: boolean;
}

const PARTS: readonly PartInput[] = [
  { key: 'host', label: 'Hostname' },
  { key: 'port', label: 'Port' },
  { key: 'database', label: 'Database Name' },
  { key: 'user', label: 'User' },
  { key: 'password', label: 'Password', secret: true },
];

/** Builds the Postgres connection string / MySQL DSN from its parts, or takes it verbatim. */
@Component({
  selector: 'app-db-connection-builder',
  imports: [
    FormsModule,
    MatFormField,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
    MatSlideToggle,
  ],
  templateUrl: './db-connection-builder.html',
  styleUrl: './db-connection-builder.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DbConnectionBuilder {
  /** Config subsystem, `notify_postgres` or `notify_mysql`. */
  readonly configKey = input.required<string>();
  /** The composed (or manually typed) connection string. */
  readonly connectionString = model('');

  protected readonly parts = PARTS;
  protected readonly manual = signal(false);
  protected readonly connection = signal<DbConnection>(EMPTY_CONNECTION);
  protected readonly isPostgres = computed(
    () => this.configKey() === 'notify_postgres',
  );
  protected readonly label = computed(() =>
    this.isPostgres() ? 'Connection String' : 'DSN String',
  );

  constructor() {
    effect(() => {
      if (!this.manual()) {
        this.connectionString.set(
          composeConnection(this.configKey(), this.connection()),
        );
      }
    });
  }

  protected setPart(key: keyof DbConnection, value: string): void {
    this.connection.update((current) => ({ ...current, [key]: value }));
  }
}
