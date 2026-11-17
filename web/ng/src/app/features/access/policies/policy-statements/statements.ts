/** One statement of an IAM policy, normalised for display. */
export interface StatementView {
  readonly effect: string;
  readonly actions: readonly string[];
  readonly resources: readonly string[];
}

function toList(value: unknown): string[] {
  if (typeof value === 'string') {
    return [value];
  }
  return Array.isArray(value)
    ? value.filter((v): v is string => typeof v === 'string')
    : [];
}

function toStatement(raw: unknown): StatementView {
  const item = (raw ?? {}) as Record<string, unknown>;
  const effect = item['Effect'];
  return {
    effect: typeof effect === 'string' ? effect : '',
    actions: toList(item['Action']),
    resources: toList(item['Resource']),
  };
}

/** Statements of a policy document; unparsable or statement-less policies give an empty list. */
export function parseStatements(policy: string | undefined): StatementView[] {
  try {
    const doc = JSON.parse(policy || '{}') as Record<string, unknown>;
    const raw = doc['Statement'];
    const list = Array.isArray(raw) ? raw : raw ? [raw] : [];
    return list.map(toStatement);
  } catch {
    return [];
  }
}

/** Statements with an action, resource or effect containing the term (case-insensitive). */
export function filterStatements(
  statements: readonly StatementView[],
  term: string,
): StatementView[] {
  const needle = term.trim().toLowerCase();
  if (!needle) {
    return [...statements];
  }
  return statements.filter((s) =>
    [s.effect, ...s.actions, ...s.resources].some((text) =>
      text.toLowerCase().includes(needle),
    ),
  );
}
