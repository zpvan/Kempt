// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssistantPanel from "./AssistantPanel";
import type { AssistantModelConfig } from "./AssistantSettings";

const rpc = vi.hoisted(() => ({
  queryData: {} as Record<string, unknown>,
  chatCalls: [] as Array<Record<string, unknown>>,
}));

vi.mock("@/providers/preferences", () => ({
  usePreferences: () => ({ t: (key: string) => key }),
}));

vi.mock("@/services/rpc", () => ({
  useRpcQuery: (method: string) => ({
    data: rpc.queryData[method],
    refetch: vi.fn(),
  }),
  useRpcMutation: (method: string) => ({
    isPending: false,
    mutate: (input: unknown, options?: { onSuccess?: (value: unknown) => void }) => {
      if (method === "assistant.chat.chat") {
        rpc.chatCalls.push(input as Record<string, unknown>);
        options?.onSuccess?.({ text: "ok", actions: [], tasks: [] });
      }
    },
  }),
}));

const modelA: AssistantModelConfig = {
  id: "model-uuid-A",
  provider: "kimi",
  name: "Kimi Old A",
  baseUrl: "https://api.kimi.com/coding/v1",
  model: "k3",
  isDefault: true,
  createdAt: "2027-01-02T00:00:00Z",
  authMethod: "oauth",
};

const modelC: AssistantModelConfig = {
  ...modelA,
  id: "model-uuid-C",
  name: "Kimi New C",
  model: "k3.2-flash",
};

let container: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
    setItem: (k: string, v: string) => { store.set(k, String(v)); },
    removeItem: (k: string) => { store.delete(k); },
    clear: () => { store.clear(); },
  });
  rpc.chatCalls.length = 0;
  rpc.queryData = {
    "assistant.models.list": [modelA],
    "assistant.chat.history": [],
    "assistant.chat.actions": [],
  };
  Element.prototype.hasPointerCapture = () => false;
  Element.prototype.setPointerCapture = () => {};
  Element.prototype.releasePointerCapture = () => {};
  Element.prototype.scrollIntoView = () => {};
  Element.prototype.scrollTo = () => {};
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => { root.unmount(); });
  container.remove();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

describe("AssistantPanel model selection", () => {
  it("switches to surviving model when selected model is deleted and uses custom styled select", async () => {
    await act(async () => {
      root.render(<AssistantPanel workspaceId="admin" onClose={() => {}} onTasks={() => {}} />);
    });

    expect(container.querySelector(".assistant-model-bar select")).toBeNull();

    const trigger = () => container.querySelector<HTMLButtonElement>('[role="combobox"]')!;
    expect(trigger().textContent).toContain("Kimi Old A");

    rpc.queryData["assistant.models.list"] = [modelC];
    await act(async () => {
      root.render(<AssistantPanel workspaceId="admin" onClose={() => {}} onTasks={() => {}} />);
    });

    expect(trigger().textContent).toContain("Kimi New C");
    expect(trigger().textContent).not.toContain("Kimi Old A");

    await act(async () => { trigger().click(); });
    const content = document.body.querySelector('[data-slot="select-content"]');
    expect(content).not.toBeNull();
    expect(content!.className).toContain("bg-popover");
    await act(async () => { trigger().click(); });

    const textarea = container.querySelector("textarea")!;
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
    await act(async () => {
      setter?.call(textarea, "hello");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const form = container.querySelector("form.assistant-composer")!;
    await act(async () => {
      form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });

    expect(rpc.chatCalls.length).toBe(1);
    expect(rpc.chatCalls[0].modelId).toBe("model-uuid-C");
  });
});
