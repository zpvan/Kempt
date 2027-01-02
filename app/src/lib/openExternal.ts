export async function openExternal(url: string): Promise<void> {
  try {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
    return;
  } catch {
    // Running outside Tauri webview or opener plugin unavailable.
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
