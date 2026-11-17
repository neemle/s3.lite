export interface Point {
  /** Epoch seconds. */
  readonly x: number;
  readonly y: number;
}

export interface LineSeries {
  readonly label: string;
  readonly color: string;
  readonly points: readonly Point[];
}

export interface BarDatum {
  readonly label: string;
  readonly value: number;
}

export interface Slice {
  readonly label: string;
  readonly value: number;
  readonly color: string;
}

export type ValueFormatter = (value: number) => string;

/** Categorical palette that stays readable on the light and dark surfaces. */
export const CHART_COLORS: readonly string[] = [
  '#2781b0',
  '#18bf42',
  '#ffab0f',
  '#c83b51',
  '#8a63d2',
  '#17a2b8',
  '#e0699a',
  '#7f8c8d',
];

export function colorAt(index: number): string {
  return CHART_COLORS[index % CHART_COLORS.length];
}
