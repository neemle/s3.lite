/** Subset of the base64 JSON "customStyles" the server may embed in the session. */
export interface CustomStyles {
  backgroundColor?: string;
  fontColor?: string;
  borderColor?: string;
  boxBackground?: string;
  loaderColor?: string;
  linkColor?: string;
  okColor?: string;
  errorColor?: string;
  warnColor?: string;
  buttonStyles?: { backgroundColor?: string; textColor?: string };
}

/** CSS custom properties (design tokens) overridden by custom styles. */
export function customStyleTokens(
  styles: CustomStyles,
): Record<string, string | undefined> {
  return {
    '--silo-bg': styles.backgroundColor,
    '--silo-text': styles.fontColor,
    '--silo-border': styles.borderColor,
    '--silo-surface': styles.boxBackground,
    '--silo-loader': styles.loaderColor,
    '--silo-link': styles.linkColor,
    '--silo-success': styles.okColor,
    '--silo-danger': styles.errorColor,
    '--silo-warning': styles.warnColor,
    '--silo-primary': styles.buttonStyles?.backgroundColor,
    '--silo-on-primary': styles.buttonStyles?.textColor,
  };
}

export function decodeCustomStyles(
  encoded: string | undefined,
): CustomStyles | null {
  if (!encoded) {
    return null;
  }
  try {
    return JSON.parse(atob(encoded)) as CustomStyles;
  } catch (error) {
    console.error('Error processing override styles, skipping.', error);
    return null;
  }
}
