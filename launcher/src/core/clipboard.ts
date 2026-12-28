/* Clipboard access can be missing or denied by the webview. Callers decide
   how to tell the user, so keep the write result boolean instead of throwing. */
export async function copyText(
  text: string,
  write: (value: string) => Promise<void> = (value) =>
    navigator.clipboard.writeText(value),
): Promise<boolean> {
  try {
    await write(text);
    return true;
  } catch {
    return false;
  }
}
