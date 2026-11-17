import { Injectable, computed, inject, signal } from '@angular/core';
import { Configuration } from '../../../api/models/configuration';
import { listState } from '../../../shared/list-state';
import { FIELDS } from '../data/field-defs';
import {
  FieldValues,
  buildOverrides,
  buildValues,
  hasMissingRequired,
  toPayload,
} from '../data/field-values';
import { SettingsApi } from '../data/settings-api';

/** Server state and edits of one configuration section (one instance per section component). */
@Injectable()
export class SubsystemFormStore {
  private readonly api = inject(SettingsApi);
  private readonly list = listState<Configuration>();
  private readonly subsystemId = signal('');
  private readonly edits = signal<FieldValues>({});
  private readonly savingState = signal(false);

  readonly configs = this.list.items;
  readonly loading = this.list.loading;
  readonly error = this.list.error;
  readonly saving = this.savingState.asReadonly();
  readonly fields = computed(() => FIELDS[this.subsystemId()] ?? []);

  private readonly stored = computed(
    () => this.list.items()[0]?.key_values ?? [],
  );
  readonly overrides = computed(() =>
    buildOverrides(this.fields(), this.stored()),
  );
  readonly values = computed<FieldValues>(() => ({
    ...buildValues(this.fields(), this.stored()),
    ...this.edits(),
  }));
  readonly canSave = computed(
    () =>
      !this.saving() &&
      !hasMissingRequired(this.fields(), this.values(), this.overrides()),
  );

  load(subsystem: string): Promise<void> {
    this.subsystemId.set(subsystem);
    this.edits.set({});
    return this.list.load(() => this.api.info(subsystem));
  }

  edit(name: string, value: string): void {
    this.edits.update((edits) => ({ ...edits, [name]: value }));
  }

  /** Saves the form; resolves to whether the server needs a restart. */
  async save(): Promise<boolean> {
    const id = this.subsystemId();
    const payload = toPayload(this.fields(), this.values(), this.overrides());
    this.savingState.set(true);
    try {
      const restart = await this.api.save(id, payload);
      await this.load(id);
      return restart;
    } finally {
      this.savingState.set(false);
    }
  }

  async restoreDefaults(): Promise<void> {
    const id = this.subsystemId();
    await this.api.reset(id);
    await this.load(id);
  }
}
