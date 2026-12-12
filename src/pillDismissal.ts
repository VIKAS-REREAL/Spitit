export const ERROR_READING_GRACE_MS = 1800;

// A press that started during the grace period, or before the error appeared,
// must not count as a new outside click when the grace period expires.
export function shouldDismissError(
  previousButtons: number | null,
  buttons: number,
  outside: boolean,
  ageMs: number,
) {
  return previousButtons !== null && (buttons & ~previousButtons) !== 0 && outside && ageMs >= ERROR_READING_GRACE_MS;
}
