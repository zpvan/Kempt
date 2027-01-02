export function formatChatError(reason: unknown, fallback: string): string {
  const detail = reason instanceof Error
    ? reason.message.trim()
    : typeof reason === "object" && reason !== null && "message" in reason
      ? String((reason as { message: unknown }).message).trim()
      : typeof reason === "string"
        ? reason.trim()
        : "";
  return detail ? `${fallback}\n${detail}` : fallback;
}
