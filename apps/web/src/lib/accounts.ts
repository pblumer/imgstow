// Rules of server accounts the forms check before asking the server
// (the server checks them again; ADR 0054).

/** Fewest characters of a password, as on the server. */
export const MIN_PASSWORD_CHARS = 10;

/** An error key for a new password and its repetition, or null when fine. */
export function passwordProblem(password: string, repeat: string): 'account.tooShort' | 'account.mismatch' | null {
  if ([...password].length < MIN_PASSWORD_CHARS) return 'account.tooShort';
  if (password !== repeat) return 'account.mismatch';
  return null;
}
