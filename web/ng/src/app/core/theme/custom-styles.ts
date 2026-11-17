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
    '--s3l-bg': styles.backgroundColor,
    '--s3l-text': styles.fontColor,
    '--s3l-border': styles.borderColor,
    '--s3l-surface': styles.boxBackground,
    '--s3l-loader': styles.loaderColor,
    '--s3l-link': styles.linkColor,
    '--s3l-success': styles.okColor,
    '--s3l-danger': styles.errorColor,
    '--s3l-warning': styles.warnColor,
    '--s3l-primary': styles.buttonStyles?.backgroundColor,
    '--s3l-on-primary': styles.buttonStyles?.textColor,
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
