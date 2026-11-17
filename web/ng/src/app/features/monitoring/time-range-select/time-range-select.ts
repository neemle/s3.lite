import { ChangeDetectionStrategy, Component, model } from '@angular/core';
import {
  MatButtonToggle,
  MatButtonToggleGroup,
} from '@angular/material/button-toggle';

export interface RangePreset {
  readonly label: string;
  readonly seconds: number;
}

export const RANGE_PRESETS: readonly RangePreset[] = [
  { label: '15m', seconds: 15 * 60 },
  { label: '1h', seconds: 3600 },
  { label: '6h', seconds: 6 * 3600 },
  { label: '24h', seconds: 24 * 3600 },
  { label: '7d', seconds: 7 * 24 * 3600 },
];

export const DEFAULT_SPAN_SECONDS = 3600;

/** Relative time range ("last N") of the metrics charts; replaces the React date-range picker. */
@Component({
  selector: 'app-time-range-select',
  imports: [MatButtonToggle, MatButtonToggleGroup],
  templateUrl: './time-range-select.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TimeRangeSelect {
  /** Selected span in seconds. */
  readonly span = model(DEFAULT_SPAN_SECONDS);
  protected readonly presets = RANGE_PRESETS;
}
