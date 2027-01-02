import { describe, expect, it } from "vitest";
import { WorkspaceError } from "@/services/workspace";
import { formatChatError } from "./chatError";

describe("formatChatError", () => {
  it("includes fallback hint and backend message for WorkspaceError", () => {
    const text = formatChatError(new WorkspaceError("SECRET_STORE", "Kimi sign-in has expired; please sign in with Kimi again"), "模型调用失败");
    expect(text).toContain("模型调用失败");
    expect(text).toContain("Kimi sign-in has expired");
  });

  it("includes HTTP details from upstream failure", () => {
    const text = formatChatError(new WorkspaceError("NETWORK", "Chat failed with HTTP 400: model not supported"), "模型调用失败");
    expect(text).toContain("Chat failed with HTTP 400");
  });

  it("falls back to hint when error has no message", () => {
    expect(formatChatError(null, "模型调用失败")).toBe("模型调用失败");
    expect(formatChatError(new Error("   "), "模型调用失败")).toBe("模型调用失败");
  });
});
