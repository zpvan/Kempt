// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { openUrl } from "@tauri-apps/plugin-opener";
import { openExternal } from "./openExternal";

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(),
}));

const mockedOpenUrl = vi.mocked(openUrl);

describe("openExternal", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it("uses Tauri openUrl when plugin succeeds", async () => {
    mockedOpenUrl.mockResolvedValueOnce(undefined);
    const spy = vi.spyOn(window, "open");
    await openExternal("https://www.kimi.com/code");
    expect(mockedOpenUrl).toHaveBeenCalledWith("https://www.kimi.com/code");
    expect(spy).not.toHaveBeenCalled();
  });
  it("falls back to window.open when Tauri bridge is unavailable", async () => {
    mockedOpenUrl.mockRejectedValueOnce(new Error("no tauri bridge"));
    const spy = vi.spyOn(window, "open").mockReturnValue(null);
    await openExternal("https://www.kimi.com/auth");
    expect(spy).toHaveBeenCalledWith(
      "https://www.kimi.com/auth",
      "_blank",
      "noopener,noreferrer"
    );
  });
});
