// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssistantSettings, { type AssistantModelConfig } from "./AssistantSettings";

const rpcMocks = vi.hoisted(() => ({
  handlers: new Map<string, (input: unknown) => unknown>(),
  mutateCalls: [] as Array<{ method: string; input: unknown }>,
}));

vi.mock("@tanstack/react-query", () => ({
  useQueryClient: () => ({ setQueryData: vi.fn() }),
}));

vi.mock("@/providers/preferences", async () => {
  const { translate } = await import("@/lib/i18n");
  return {
    usePreferences: () => ({
      t: (key: Parameters<typeof translate>[1], values?: Record<string, string | number>) => translate("zh", key, values),
    }),
  };
});

vi.mock("@/services/rpc", () => ({
  useRpcMutation: (method: string) => ({
    isPending: false,
    mutate: (input: unknown, options?: { onSuccess?: (data: unknown) => void; onError?: (error: Error) => void }) => {
      rpcMocks.mutateCalls.push({ method, input });
      Promise.resolve()
        .then(() => {
          const handler = rpcMocks.handlers.get(method);
          if (!handler) throw new Error(`Unhandled RPC ${method}`);
          return handler(input);
        })
        .then((data) => options?.onSuccess?.(data))
        .catch((error) => options?.onError?.(error instanceof Error ? error : new Error(String(error))));
    },
    mutateAsync: async (input: unknown) => {
      rpcMocks.mutateCalls.push({ method, input });
      const handler = rpcMocks.handlers.get(method);
      if (!handler) throw new Error(`Unhandled RPC ${method}`);
      return handler(input);
    },
  }),
}));

const savedModel: AssistantModelConfig = {
  id: "existing-1",
  provider: "kimi",
  name: "Kimi Old",
  baseUrl: "https://api.moonshot.cn/v1",
  model: "kimi-for-coding",
  isDefault: true,
  createdAt: "2027-01-02T00:00:00Z",
  authMethod: "apiKey",
};

let container: HTMLDivElement;
let root: Root;

const tick = async (ms = 20) => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
};

const clickButton = async (testId: string) => {
  const button = container.querySelector<HTMLButtonElement>(`[data-testid="${testId}"]`);
  expect(button, `button ${testId} should exist`).not.toBeNull();
  await act(async () => {
    button!.click();
  });
};

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  rpcMocks.handlers.clear();
  rpcMocks.mutateCalls.length = 0;
  rpcMocks.handlers.set("assistant.models.available", () => ({ models: [{ id: "kimi-for-coding" }], defaultModelId: "kimi-for-coding" }));
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => {
    root.unmount();
  });
  container.remove();
});

describe("AssistantSettings Kimi auth", () => {
  it("switches between OAuth and API Key defaults", async () => {
    await act(async () => {
      root.render(<AssistantSettings models={[]} onDone={() => {}} />);
    });
    const addButton = container.querySelector<HTMLButtonElement>(".add-model-button")!;
    await act(async () => { addButton.click(); });

    const baseInput = () => container.querySelector<HTMLInputElement>('[data-testid="base-url-input"]')!;
    expect(baseInput().value).toBe("https://api.kimi.com/coding/v1");
    expect(container.querySelector('[data-testid="api-key-input"]')).toBeNull();

    await clickButton("kimi-region-global");
    expect(baseInput().value).toBe("https://api.kimi.ai/coding/v1");

    await clickButton("kimi-auth-apiKey");
    expect(baseInput().value).toBe("https://api.moonshot.cn/v1");
    expect(container.querySelector('[data-testid="api-key-input"]')).not.toBeNull();

    await clickButton("kimi-auth-oauth");
    expect(baseInput().value).toBe("https://api.kimi.com/coding/v1");
    expect(container.querySelector('[data-testid="api-key-input"]')).toBeNull();
  });

  it("polls device code login and saves OAuth model with session id", async () => {
    let pollCount = 0;
    rpcMocks.handlers.set("assistant.oauth.start", () => ({
      sessionId: "sess-oauth-1",
      userCode: "ABCD-1234",
      verificationUri: "https://www.kimi.com/code/authorize_device",
      verificationUriComplete: "https://www.kimi.com/code/authorize_device?code=ABCD-1234",
      expiresIn: 300,
      interval: 0,
    }));
    rpcMocks.handlers.set("assistant.oauth.poll", () => {
      pollCount += 1;
      return { status: pollCount < 2 ? "pending" : "success", interval: 0 };
    });

    await act(async () => {
      root.render(<AssistantSettings models={[]} onDone={() => {}} />);
    });
    const addButton = container.querySelector<HTMLButtonElement>(".add-model-button")!;
    await act(async () => { addButton.click(); });
    await clickButton("kimi-oauth-start");
    await tick(30);

    expect(container.textContent).toContain("已登录");
    const modelInput = container.querySelector<HTMLInputElement>('[data-testid="model-id-input"]')!;
    expect(modelInput.value).toBe("kimi-for-coding");

    const form = container.querySelector("form.model-form")!;
    await act(async () => {
      form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    await tick(10);

    const saveCall = rpcMocks.mutateCalls.find((call) => call.method === "assistant.models.save");
    expect(saveCall).toBeDefined();
    const payload = saveCall!.input as Record<string, unknown>;
    expect(payload.authMethod).toBe("oauth");
    expect(payload.oauthSessionId).toBe("sess-oauth-1");
  });

  it("stops polling when the form is closed", async () => {
    let pollCount = 0;
    rpcMocks.handlers.set("assistant.oauth.start", () => ({
      sessionId: "sess-stop",
      userCode: "STOP-1",
      verificationUri: "https://www.kimi.com/code/authorize_device",
      verificationUriComplete: "https://www.kimi.com/code/authorize_device?code=STOP-1",
      expiresIn: 300,
      interval: 0,
    }));
    rpcMocks.handlers.set("assistant.oauth.poll", () => {
      pollCount += 1;
      return { status: "pending", interval: 0 };
    });

    await act(async () => {
      root.render(<AssistantSettings models={[savedModel]} onDone={() => {}} />);
    });
    const addButton = container.querySelector<HTMLButtonElement>(".add-model-button")!;
    await act(async () => { addButton.click(); });
    await clickButton("kimi-oauth-start");
    await tick(30);
    const beforeClose = pollCount;
    expect(beforeClose).toBeGreaterThan(0);

    const closeButton = container.querySelector<HTMLButtonElement>(".model-form-title button")!;
    await act(async () => { closeButton.click(); });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(pollCount).toBe(beforeClose);
  });

  it("uses custom styled model suggestions instead of native datalist", async () => {
    rpcMocks.handlers.set("assistant.models.available", () => ({
      models: [{ id: "k3.2-flash", displayName: "K3.2 Flash" }, { id: "k3.1-pro", displayName: "K3.1 Pro" }],
      defaultModelId: "k3.2-flash",
      fallback: false,
    }));
    await act(async () => {
      root.render(<AssistantSettings models={[]} onDone={() => {}} />);
    });
    const addButton = container.querySelector<HTMLButtonElement>(".add-model-button")!;
    await act(async () => { addButton.click(); });
    const loadButton = Array.from(container.querySelectorAll("button")).find((b) => b.textContent?.includes("读取可用模型"))!;
    await act(async () => { loadButton.click(); });
    await tick(20);

    expect(container.querySelector("datalist")).toBeNull();
    const modelInput = container.querySelector<HTMLInputElement>('[data-testid="model-id-input"]')!;
    await act(async () => {
      modelInput.focus();
      modelInput.dispatchEvent(new Event("focusin", { bubbles: true }));
    });

    const list = container.querySelector('[data-testid="model-suggestions"]');
    expect(list, "custom suggestion list should be visible").not.toBeNull();
    expect(list!.getAttribute("role")).toBe("listbox");
    const option = container.querySelector<HTMLElement>('[data-suggestion-id="k3.1-pro"]')!;
    expect(option).not.toBeNull();
    await act(async () => {
      option.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
    });
    expect(modelInput.value).toBe("k3.1-pro");
    expect(container.querySelector('[data-testid="model-suggestions"]')).toBeNull();
  });
});



describe("AssistantSettings MiniMax auth", () => {
  it("switches MiniMax between OAuth, global and API Key defaults", async () => {
    await act(async () => {
      root.render(<AssistantSettings models={[]} onDone={() => {}} />);
    });
    await act(async () => {
      container.querySelector<HTMLButtonElement>(".add-model-button")!.click();
    });
    const mmBtn = Array.from(container.querySelectorAll<HTMLButtonElement>(".segment-control.two button")).find((b) => b.textContent === "MiniMax")!;
    await act(async () => { mmBtn.click(); });

    const baseInput = () => container.querySelector<HTMLInputElement>('[data-testid="base-url-input"]')!;
    expect(baseInput().value).toBe("https://api.minimaxi.com/anthropic");
    expect(container.querySelector('[data-testid="api-key-input"]')).toBeNull();
    expect(container.querySelector('[data-testid="kimi-oauth-start"]')!.textContent).toContain("使用 MiniMax 登录");

    await clickButton("kimi-region-global");
    expect(baseInput().value).toBe("https://api.minimax.io/anthropic");

    await clickButton("kimi-auth-apiKey");
    expect(baseInput().value).toBe("https://api.minimax.cn/v1");
    expect(container.querySelector<HTMLInputElement>('[data-testid="api-key-input"]')!.type).toBe("password");

    await clickButton("kimi-auth-oauth");
    expect(baseInput().value).toBe("https://api.minimaxi.com/anthropic");
    expect(container.querySelector('[data-testid="api-key-input"]')).toBeNull();
    expect(container.querySelector("select")).toBeNull();
    expect(container.querySelector("datalist")).toBeNull();
  });

  it("logs in with MiniMax OAuth and saves with authMethod and session id", async () => {
    let pollCount = 0;
    rpcMocks.handlers.set("assistant.oauth.start", () => ({
      sessionId: "mm-sess-1",
      userCode: "MM12-3456",
      verificationUri: "https://platform.minimaxi.com/oauth-authorize?user_code=MM12-3456",
      verificationUriComplete: "https://platform.minimaxi.com/oauth-authorize?user_code=MM12-3456",
      expiresIn: 300,
      interval: 0,
    }));
    rpcMocks.handlers.set("assistant.oauth.poll", () => {
      pollCount += 1;
      return { status: pollCount < 2 ? "pending" : "success", interval: 0 };
    });
    rpcMocks.handlers.set("assistant.models.available", (input) => {
      const provider = (input as { provider: string }).provider;
      if (provider === "minimax") return { models: [{ id: "MiniMax-M3" }], defaultModelId: "MiniMax-M3", fallback: false };
      return { models: [{ id: "kimi-for-coding" }], defaultModelId: "kimi-for-coding" };
    });

    await act(async () => {
      root.render(<AssistantSettings models={[]} onDone={() => {}} />);
    });
    await act(async () => {
      container.querySelector<HTMLButtonElement>(".add-model-button")!.click();
    });
    const mmBtn = Array.from(container.querySelectorAll<HTMLButtonElement>(".segment-control.two button")).find((b) => b.textContent === "MiniMax")!;
    await act(async () => { mmBtn.click(); });
    await clickButton("kimi-oauth-start");
    await tick(30);

    expect(container.textContent).toContain("已登录");
    expect(container.querySelector<HTMLInputElement>('[data-testid="model-id-input"]')!.value).toBe("MiniMax-M3");
    const startCall = rpcMocks.mutateCalls.find((c) => c.method === "assistant.oauth.start");
    expect((startCall!.input as { provider: string }).provider).toBe("minimax");

    await act(async () => {
      container.querySelector("form.model-form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    await tick(10);
    const saveCall = rpcMocks.mutateCalls.find((c) => c.method === "assistant.models.save");
    const payload = saveCall!.input as Record<string, unknown>;
    expect(payload.provider).toBe("minimax");
    expect(payload.authMethod).toBe("oauth");
    expect(payload.oauthSessionId).toBe("mm-sess-1");
    expect(container.querySelector("select")).toBeNull();
    expect(container.querySelector("datalist")).toBeNull();
  });
});
