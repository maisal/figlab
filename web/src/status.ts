/** Keep the worker's diagnostic visible so the user can correct the input. */
export function statusMessage(reason: unknown): string {
  return reason instanceof Error && reason.message
    ? reason.message
    : "Could not plot this file. Use a UTF-8 CSV with a header and two numeric columns sorted by the first.";
}
