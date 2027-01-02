// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AssistantPanel from "./AssistantPanel";
import type { AssistantModelConfig } from "./AssistantSettings";

type MockSession = { id: string; workspaceId: string; title: string; createdAt: number; updatedAt: number };
type MockMessage = { id: string; sessionId: string; role: "user" | "assistant"; content: string; createdAt: number };

const rpc = vi.hoisted(() => ({
  models: [] as unknown[],
  sessions: [] as Array<{ id: string; workspaceId: string; title: string; createdAt: number; updatedAt: number }>,
  messages: [] as Array<{ id: string; sessionId: string; role: "user" | "assistant"; content: string; createdAt: number }>,
  chatCalls: [] as Array<Record<string, unknown>>,
  renameCalls: [] as Array<Record<string, unknown>>,
  deleteCalls: [] as Array<Record<string, unknown>>,
  otherCalls: [] as string[],
  historyPayloads: [] as Array<Record<string, unknown>>,
  nextSeq: 1,
  msgVersion: 0,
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

vi.mock("@/services/rpc", async () => {
  const { useState } = await import("react");
  const EMPTY_ACTIONS: never[] = [];
  const histCache = new Map<string, unknown[]>();
  const runMutation = (method: string, input: Record<string, unknown>) => {
    if (method === "assistant.chat.chat") {
      rpc.chatCalls.push(input);
      const sid = (input.sessionId as string) || ("sess-new-" + rpc.nextSeq++);
      let session = rpc.sessions.find((s) => s.id === sid);
      if (!session) {
        session = { id: sid, workspaceId: String(input.workspaceId), title: String(input.message).slice(0, 24), createdAt: Date.now(), updatedAt: Date.now() };
        rpc.sessions = [session, ...rpc.sessions];
      } else {
        rpc.sessions = [session, ...rpc.sessions.filter((s) => s.id !== sid)];
      }
      const base = Date.now();
      rpc.messages = [...rpc.messages, { id: "u-" + rpc.nextSeq++, sessionId: sid, role: "user", content: String(input.message), createdAt: base }, { id: "a-" + rpc.nextSeq++, sessionId: sid, role: "assistant", content: "ok", createdAt: base + 1 }];
      rpc.msgVersion += 1;
      return { text: "ok", actions: [], tasks: [], session };
    }
    if (method === "assistant.sessions.rename") {
      rpc.renameCalls.push(input);
      const updated = rpc.sessions.map((s) => (s.id === input.sessionId ? { ...s, title: String(input.title) } : s));
      rpc.sessions = updated;
      return updated.find((s) => s.id === input.sessionId) ?? { id: input.sessionId, title: input.title };
    }
    if (method === "assistant.sessions.delete") {
      rpc.deleteCalls.push(input);
      rpc.sessions = rpc.sessions.filter((s) => s.id !== input.sessionId);
      rpc.messages = rpc.messages.filter((m) => m.sessionId !== input.sessionId);
      rpc.msgVersion += 1;
      return { success: true };
    }
    rpc.otherCalls.push(method);
    return {};
  };

  return {
    useRpcQuery: (method: string, payload?: Record<string, unknown>, enabled = true) => {
      const [, bump] = useState(0);
      if (method === "assistant.chat.history" && enabled !== false && payload) rpc.historyPayloads.push(payload);
      let data: unknown;
      if (enabled !== false) {
        if (method === "assistant.models.list") data = rpc.models;
        else if (method === "assistant.sessions.list") data = rpc.sessions;
        else if (method === "assistant.chat.history") {
          const ck = String(payload?.sessionId) + ":" + rpc.msgVersion;
          if (!histCache.has(ck)) histCache.set(ck, rpc.messages.filter((m) => m.sessionId === payload?.sessionId).map((m) => ({ ...m })));
          data = histCache.get(ck);
        }
        else if (method === "assistant.chat.actions") data = EMPTY_ACTIONS;
      }
      return { data, refetch: () => { bump((v) => v + 1); return Promise.resolve({ data }); } };
    },
    useRpcMutation: (method: string) => ({
      isPending: false,
      mutate: (input: Record<string, unknown>, options?: { onSuccess?: (value: unknown) => void; onError?: (error: Error) => void }) => {
        try { options?.onSuccess?.(runMutation(method, input)); } catch (err) { options?.onError?.(err as Error); }
      },
      mutateAsync: async (input: Record<string, unknown>) => runMutation(method, input),
    }),
  };
});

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

const modelC: AssistantModelConfig = { ...modelA, id: "model-uuid-C", name: "Kimi New C", model: "k3.2-flash" };
const makeSession = (id: string, title: string, ts: number, workspaceId = "admin"): MockSession => ({ id, workspaceId, title, createdAt: ts, updatedAt: ts });
const makeMsg = (id: string, sessionId: string, role: "user" | "assistant", content: string): MockMessage => ({ id, sessionId, role, content, createdAt: 1 });

let container: HTMLDivElement;
let root: Root;
const tick = async (ms = 10) => { await act(async () => { await new Promise((r) => setTimeout(r, ms)); }); };
const clickTestId = async (testId: string) => {
  const el = container.querySelector<HTMLElement>(`[data-testid="${testId}"]`);
  expect(el, `element ${testId}`).not.toBeNull();
  await act(async () => { el!.click(); });
};

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
    setItem: (k: string, v: string) => { store.set(k, String(v)); },
    removeItem: (k: string) => { store.delete(k); },
    clear: () => { store.clear(); },
  });
  rpc.models = [modelA];
  rpc.sessions = [];
  rpc.messages = [];
  rpc.chatCalls.length = 0;
  rpc.renameCalls.length = 0;
  rpc.deleteCalls.length = 0;
  rpc.otherCalls.length = 0;
  rpc.historyPayloads.length = 0;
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

const renderPanel = async (workspaceId = "admin") => {
  await act(async () => { root.render(<AssistantPanel workspaceId={workspaceId} onClose={() => {}} onTasks={() => {}} />); });
};
const typeIntoInput = async (selector: string, value: string) => {
  const el = container.querySelector<HTMLTextAreaElement | HTMLInputElement>(selector)!;
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")?.set?.call(el, value);
  await act(async () => { el.dispatchEvent(new Event("input", { bubbles: true })); });
};
const submitComposer = async () => {
  await act(async () => { container.querySelector("form.assistant-composer")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
  await tick(10);
};

describe("AssistantPanel model selection", () => {
  it("switches to surviving model when selected model is deleted and uses custom styled select", async () => {
    await renderPanel();
    expect(container.querySelector(".assistant-model-bar select")).toBeNull();
    const trigger = () => container.querySelector<HTMLButtonElement>('[role="combobox"]')!;
    expect(trigger().textContent).toContain("Kimi Old A");
    rpc.models = [modelC];
    await renderPanel();
    expect(trigger().textContent).toContain("Kimi New C");
    expect(trigger().textContent).not.toContain("Kimi Old A");
    await act(async () => { trigger().click(); });
    const content = document.body.querySelector('[data-slot="select-content"]');
    expect(content).not.toBeNull();
    await act(async () => { trigger().click(); });
    await typeIntoInput("form.assistant-composer textarea", "hello");
    await submitComposer();
    expect(rpc.chatCalls.length).toBe(1);
    expect(rpc.chatCalls[0].modelId).toBe("model-uuid-C");
  });
});

describe("AssistantPanel multi-session", () => {
  it("selects latest session by default and switches session via popover", async () => {
    rpc.sessions = [makeSession("s2", "最近会话", 200), makeSession("s1", "较早会话", 100)];
    rpc.messages = [makeMsg("m1", "s1", "user", "早期内容"), makeMsg("m2", "s2", "user", "最新内容")];
    await renderPanel();
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("最近会话");
    expect(container.textContent).toContain("最新内容");
    expect(container.textContent).not.toContain("早期内容");

    await clickTestId("session-list-toggle");
    expect(container.querySelector('[data-testid="session-popover"]')).not.toBeNull();
    await act(async () => { (container.querySelector('[data-session-id="s1"]') as HTMLButtonElement).click(); });
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("较早会话");
    expect(container.textContent).toContain("早期内容");
    expect(container.textContent).not.toContain("最新内容");
    expect(localStorage.getItem("kempt.assistant.session.admin")).toBe("s1");
    expect(container.querySelector("select")).toBeNull();
    expect(container.querySelector("datalist")).toBeNull();
  });

  it("new session draft sends nothing until first message creates session", async () => {
    rpc.sessions = [makeSession("s1", "已有会话", 100)];
    await renderPanel();
    await clickTestId("new-session-button");
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("新会话");
    expect(rpc.chatCalls.length).toBe(0);
    expect(rpc.otherCalls.length).toBe(0);
    expect(localStorage.getItem("kempt.assistant.session.admin")).toBeNull();

    await typeIntoInput("form.assistant-composer textarea", "这是第一条消息");
    await submitComposer();
    expect(rpc.chatCalls.length).toBe(1);
    expect("sessionId" in rpc.chatCalls[0]).toBe(false);
    const newId = localStorage.getItem("kempt.assistant.session.admin");
    expect(newId).toBeTruthy();
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("这是第一条消息");
    expect(container.textContent).toContain("ok");
  });

  it("remembers per-workspace session selection", async () => {
    rpc.sessions = [makeSession("a1", "A 工作区会话", 100, "admin")];
    await renderPanel("admin");
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("A 工作区会话");
    rpc.sessions = [makeSession("b1", "B 工作区会话", 200, "ws2")];
    await renderPanel("ws2");
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("B 工作区会话");
  });

  it("renames session inline with empty guard and escape cancel", async () => {
    rpc.sessions = [makeSession("s1", "原标题", 100)];
    await renderPanel();
    await clickTestId("session-list-toggle");
    await clickTestId("rename-session-s1");
    await typeIntoInput('[data-testid="rename-session-input"]', "   ");
    await clickTestId("confirm-rename-session");
    expect(rpc.renameCalls.length).toBe(0);
    await typeIntoInput('[data-testid="rename-session-input"]', "周会纪要");
    await clickTestId("confirm-rename-session");
    await tick(10);
    expect(rpc.renameCalls.length).toBe(1);
    expect(rpc.renameCalls[0].title).toBe("周会纪要");
    expect(rpc.renameCalls[0].sessionId).toBe("s1");
    expect(container.querySelector('[data-testid="rename-session-input"]')).toBeNull();
    await clickTestId("rename-session-s1");
    const input2 = container.querySelector<HTMLInputElement>('[data-testid="rename-session-input"]')!;
    await act(async () => { input2.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(container.querySelector('[data-testid="rename-session-input"]')).toBeNull();
    expect(rpc.renameCalls.length).toBe(1);
  });
it("deletes sessions with confirmation and correct fallback selection", async () => {
    rpc.sessions = [makeSession("sA", "会话甲", 200), makeSession("sB", "会话乙", 100)];
    rpc.messages = [makeMsg("mA", "sA", "user", "甲消息"), makeMsg("mB", "sB", "user", "乙消息")];
    await renderPanel();
    await clickTestId("session-list-toggle");

    await clickTestId("delete-session-sB");
    await clickTestId("cancel-delete-session");
    expect(rpc.deleteCalls.length).toBe(0);

    await clickTestId("delete-session-sB");
    await clickTestId("confirm-delete-session");
    await tick(10);
    expect(rpc.deleteCalls).toEqual([{ workspaceId: "admin", sessionId: "sB" }]);
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("会话甲");
    expect(container.textContent).toContain("甲消息");
    expect(container.querySelector('[data-testid="session-popover"]')).not.toBeNull();

    await clickTestId("delete-session-sA");
    await clickTestId("confirm-delete-session");
    await tick(10);
    expect(rpc.deleteCalls.length).toBe(2);
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("新会话");
    expect(localStorage.getItem("kempt.assistant.session.admin")).toBeNull();
    expect(container.textContent).not.toContain("甲消息");
  });

  it("switches to remaining session when deleting the current one", async () => {
    rpc.sessions = [makeSession("sA", "会话甲", 200), makeSession("sB", "会话乙", 100)];
    await renderPanel();
    await clickTestId("session-list-toggle");
    await clickTestId("delete-session-sA");
    await clickTestId("confirm-delete-session");
    await tick(10);
    expect(container.querySelector('[data-testid="current-session-title"]')!.textContent).toBe("会话乙");
  });
});
