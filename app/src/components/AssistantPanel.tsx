import { useEffect, useMemo, useRef, useState } from "react";
import { Bot, Check, Copy, FolderOpen, MessageSquarePlus, Pencil, Send, Settings, Sparkles, Trash2, UserRound, X } from "lucide-react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import type { Task } from "@/lib/tasks";
import { useRpcMutation, useRpcQuery } from "@/services/rpc";
import { usePreferences } from "@/providers/preferences";
import AssistantSettings, { type AssistantModelConfig } from "./AssistantSettings";
import { formatChatError } from "@/lib/chatError";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

type AssistantAction = { id: string; messageId?: string | null; action: string; summary: string; status: string };
type ChatMessage = { id: string; role: "user" | "assistant"; content: string; createdAt: number; actions?: AssistantAction[] };
type ChatSession = { id: string; workspaceId: string; title: string; createdAt: number; updatedAt: number };
type ChatResponse = { text: string; actions: AssistantAction[]; tasks: Task[]; session: ChatSession };
type ActionResult = { success: boolean; tasks: Task[] };
type ChatInput = { workspaceId: string; modelId?: string; sessionId?: string; message: string };

export default function AssistantPanel({ workspaceId, onClose, onTasks }: { workspaceId: string; onClose: () => void; onTasks: (tasks: Task[]) => void }) {
  const { t } = usePreferences();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [selectedModel, setSelectedModel] = useState("");
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState("");
  const [width, setWidth] = useState(() => Math.max(320, Math.min(760, Number(localStorage.getItem("kempt.assistant.width")) || 440)));
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [sessionListOpen, setSessionListOpen] = useState(false);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmingSessionId, setConfirmingSessionId] = useState<string | null>(null);
  const [sessionError, setSessionError] = useState("");
  const [latestSessionMeta, setLatestSessionMeta] = useState<ChatSession | null>(null);
  const initializedWorkspaceRef = useRef<string | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const resizeStart = useRef<{ x: number; width: number } | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [copyError, setCopyError] = useState(false);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const modelsQuery = useRpcQuery<AssistantModelConfig[]>("assistant.models.list");
  const sessionsQuery = useRpcQuery<ChatSession[]>("assistant.sessions.list", { workspaceId });
  const sessionPayload = activeSessionId ? { workspaceId, sessionId: activeSessionId } : { workspaceId };
  const historyQuery = useRpcQuery<ChatMessage[]>("assistant.chat.history", sessionPayload, activeSessionId !== null);
  const actionsQuery = useRpcQuery<AssistantAction[]>("assistant.chat.actions", sessionPayload, activeSessionId !== null);
  const models = useMemo(() => (modelsQuery.data ?? []) as AssistantModelConfig[], [modelsQuery.data]);
  const sessions = useMemo(() => (sessionsQuery.data ?? []) as ChatSession[], [sessionsQuery.data]);
  const actionItems = useMemo(() => (actionsQuery.data ?? []) as AssistantAction[], [actionsQuery.data]);
  const sessionStorageKey = "kempt.assistant.session." + workspaceId;
  useEffect(() => {
    if (modelsQuery.data) {
      const preferred = models.find((model) => model.isDefault) ?? models[0];
      setSelectedModel((current) => (current && models.some((model) => model.id === current) ? current : preferred?.id ?? ""));
      if (!models.length) setSettingsOpen(true);
    }
  }, [models, modelsQuery.data]);
  useEffect(() => {
    if (!sessionsQuery.data) return;
    if (initializedWorkspaceRef.current === workspaceId) return;
    initializedWorkspaceRef.current = workspaceId;
    const saved = localStorage.getItem(sessionStorageKey);
    const next = saved && sessions.some((s) => s.id === saved) ? saved : (sessions[0]?.id ?? null);
    setActiveSessionId(next);
    if (next) localStorage.setItem(sessionStorageKey, next);
    else localStorage.removeItem(sessionStorageKey);
  }, [workspaceId, sessions, sessionsQuery.data, sessionStorageKey]);
  useEffect(() => {
    if (!historyQuery.data) return;
    setMessages(historyQuery.data.map((message) => ({ id: message.id, role: message.role, content: message.content, createdAt: message.createdAt, actions: actionItems.filter((action) => action.messageId === message.id) })));
  }, [historyQuery.data, actionItems]);
  useEffect(() => {
    if (activeSessionId === null) setMessages([]);
  }, [activeSessionId]);
  useEffect(() => { scrollRef.current?.scrollTo({ top: scrollRef.current.scrollHeight, behavior: "smooth" }); }, [messages]);
  const chat = useRpcMutation<ChatInput, ChatResponse>("assistant.chat.chat");
  const renameSession = useRpcMutation<{ workspaceId: string; sessionId: string; title: string }, ChatSession>("assistant.sessions.rename");
  const deleteSession = useRpcMutation<{ workspaceId: string; sessionId: string }, { success: boolean }>("assistant.sessions.delete");
  const execute = useRpcMutation<{ id: string }, ActionResult>("assistant.chat.executeAction");
  const reject = useRpcMutation<{ id: string }, { success: boolean }>("assistant.chat.rejectAction");
  const send = (text?: string) => {
    const message = (text ?? input).trim();
    if (!message || chat.isPending || !models.length) return;
    const effectiveModelId = models.some((model) => model.id === selectedModel)
      ? selectedModel
      : models.find((model) => model.isDefault)?.id ?? models[0]?.id ?? "";
    setMessages((current) => [...current, { id: crypto.randomUUID(), role: "user", content: message, createdAt: Date.now() }]);
    setInput("");
    const inputPayload: ChatInput = { workspaceId, modelId: effectiveModelId || undefined, message };
    if (activeSessionId) inputPayload.sessionId = activeSessionId;
    chat.mutate(inputPayload, {
      onSuccess: (result) => {
        setActiveSessionId(result.session.id);
        setLatestSessionMeta(result.session);
        localStorage.setItem(sessionStorageKey, result.session.id);
        const messageId = crypto.randomUUID();
        setMessages((current) => [...current, { id: messageId, role: "assistant", content: result.text, createdAt: Date.now(), actions: result.actions.map((action) => ({ ...action, messageId: action.messageId ?? messageId })) }]);
        onTasks(result.tasks);
        void actionsQuery.refetch();
      },
      onError: (reason) => setMessages((current) => [...current, { id: crypto.randomUUID(), role: "assistant", content: formatChatError(reason, t("modelSwitchFailed")), createdAt: Date.now() }]),
    });
  };
  const selectSession = (id: string) => {
    setActiveSessionId(id);
    localStorage.setItem(sessionStorageKey, id);
    setMessages([]);
    setSessionListOpen(false);
    setSessionError("");
    setRenamingId(null);
    setConfirmingSessionId(null);
  };
  const startNewSessionDraft = () => {
    setSessionListOpen(false);
    setActiveSessionId(null);
    setMessages([]);
    setInput("");
    setSessionError("");
    setRenamingId(null);
    setConfirmingSessionId(null);
    localStorage.removeItem(sessionStorageKey);
  };
  const submitRename = (sessionId: string) => {
    const trimmed = renameDraft.trim();
    if (!trimmed) {
      setSessionError(t("sessionTitleRequired"));
      return;
    }
    renameSession.mutate({ workspaceId, sessionId, title: trimmed }, {
      onSuccess: (updated) => {
        setRenamingId(null);
        setSessionError("");
        setLatestSessionMeta(updated);
        void sessionsQuery.refetch();
      },
      onError: (reason) => setSessionError(reason.message),
    });
  };
  const submitDelete = (sessionId: string) => {
    const remaining = sessions.filter((s) => s.id !== sessionId);
    deleteSession.mutate({ workspaceId, sessionId }, {
      onSuccess: () => {
        setConfirmingSessionId(null);
        void sessionsQuery.refetch();
        if (sessionId === activeSessionId) {
          const nextId = remaining[0]?.id ?? null;
          setActiveSessionId(nextId);
          if (nextId) localStorage.setItem(sessionStorageKey, nextId);
          else localStorage.removeItem(sessionStorageKey);
          setMessages([]);
          setSessionListOpen(false);
        }
      },
      onError: (reason) => setSessionError(reason.message),
    });
  };
  const activeSessionObj = sessions.find((s) => s.id === activeSessionId);
  const currentSessionTitle = !activeSessionId
    ? t("newSession")
    : (activeSessionObj?.title ?? (latestSessionMeta?.id === activeSessionId ? latestSessionMeta.title : t("newSession")));
  useEffect(() => {
    const handler = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [onClose]);
  useEffect(() => () => { if (copyTimer.current) clearTimeout(copyTimer.current); }, []);
  const copyMessage = async (id: string, content: string) => {
    try {
      if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(content);
      else {
        const textarea = document.createElement("textarea");
        textarea.value = content;
        textarea.style.position = "fixed";
        textarea.style.opacity = "0";
        document.body.appendChild(textarea);
        textarea.select();
        document.execCommand("copy");
        textarea.remove();
      }
      setCopyError(false); setCopiedId(id);
      if (copyTimer.current) clearTimeout(copyTimer.current);
      copyTimer.current = setTimeout(() => setCopiedId(null), 1600);
    } catch { setCopyError(true); }
  };
  const resize = (clientX: number) => {
    if (!resizeStart.current) return;
    const next = Math.max(320, Math.min(760, resizeStart.current.width + resizeStart.current.x - clientX));
    setWidth(next);
    localStorage.setItem("kempt.assistant.width", String(next));
  };
  const renderActions = (message: ChatMessage) => {
    const actions = message.actions?.length ? message.actions : actionItems.filter((action) => action.messageId === message.id);
    if (!actions.length) return null;
    return <div className="chat-actions"><small>{t("pendingConfirmation")}</small>{actions.map((action) => <div className={`chat-action ${action.status}`} key={action.id}><span>{action.summary}</span>{action.status === "pending" ? <div><button disabled={execute.isPending || reject.isPending} onClick={() => execute.mutate({ id: action.id }, { onSuccess: (result) => { onTasks(result.tasks); void actionsQuery.refetch(); } })}><Check size={12} />{t("confirmExecute")}</button><button disabled={execute.isPending || reject.isPending} onClick={() => reject.mutate({ id: action.id }, { onSuccess: () => { void actionsQuery.refetch(); } })}><X size={12} />{t("reject")}</button></div> : <small>{t(action.status === "executed" ? "executed" : "rejected")}</small>}</div>)}</div>;
  };
  return <div className="assistant-backdrop" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
    <aside className="assistant-panel" style={{ width }} role="dialog" aria-modal="true" aria-label={t("assistant")}>
      <div className="assistant-resize-handle" role="separator" aria-orientation="vertical" aria-label={t("resizeAssistant")} title={t("resizeAssistant")} tabIndex={0} onPointerDown={(event) => { event.currentTarget.setPointerCapture(event.pointerId); resizeStart.current = { x: event.clientX, width }; }} onPointerMove={(event) => { if (resizeStart.current) resize(event.clientX); }} onPointerUp={() => { resizeStart.current = null; }} onPointerCancel={() => { resizeStart.current = null; }} onDoubleClick={() => { setWidth(440); localStorage.setItem("kempt.assistant.width", "440"); }} onKeyDown={(event) => { if (event.key === "ArrowLeft" || event.key === "ArrowRight") { event.preventDefault(); const next = Math.max(320, Math.min(760, width + (event.key === "ArrowLeft" ? 20 : -20))); setWidth(next); localStorage.setItem("kempt.assistant.width", String(next)); } }}><i /></div>
      <header className="assistant-header"><div className="assistant-title"><Bot size={22} /><div><h2>{t("assistant")}</h2><p>{t("assistantSubtitle")}</p></div></div><button className="icon-button" onClick={onClose} aria-label={t("closeAssistant")}><X size={20} /></button></header>
      <div className="assistant-session-bar">
        <span className="session-title" data-testid="current-session-title">{currentSessionTitle}</span>
        <div className="session-bar-actions">
          <button type="button" className={`icon-button small ${sessionListOpen ? "active" : ""}`} data-testid="session-list-toggle" onClick={() => setSessionListOpen((open) => !open)} aria-label={t("sessionList")} title={t("sessionList")}><FolderOpen size={15} /></button>
          <button type="button" className="icon-button small" data-testid="new-session-button" onClick={startNewSessionDraft} aria-label={t("newSession")} title={t("newSession")}><MessageSquarePlus size={15} /></button>
        </div>
      </div>
      <div className="assistant-model-bar"><Select value={selectedModel || undefined} onValueChange={setSelectedModel}>
        <SelectTrigger aria-label={t("defaultModel")} data-testid="model-switcher" className="assistant-model-trigger"><SelectValue placeholder={t("modelSettings")} /></SelectTrigger>
        <SelectContent position="popper" align="start" className="assistant-model-select-content">
          {models.map((model) => <SelectItem key={model.id} value={model.id} className="text-xs">{model.name} · {model.model}</SelectItem>)}
        </SelectContent>
      </Select><button type="button" className={`icon-button small ${settingsOpen ? "active" : ""}`} onClick={() => setSettingsOpen(!settingsOpen)} aria-label={t("modelSettings")}><Settings size={17} /></button></div>
      {copyError && <span className="copy-error">{t("copyFailed")}</span>}
      {settingsOpen ? <AssistantSettings models={models} onDone={() => setSettingsOpen(false)} /> : <>
        <div className="assistant-messages" ref={scrollRef}>{messages.length ? messages.map((message) => <article className={`chat-message ${message.role}`} key={message.id}><span className="chat-avatar">{message.role === "user" ? <UserRound size={14} /> : <Bot size={14} />}</span><div className="chat-bubble">{message.role === "assistant" && <button className="chat-copy" onClick={() => void copyMessage(message.id, message.content)} aria-label={copiedId === message.id ? t("copied") : t("copy")} title={copiedId === message.id ? t("copied") : t("copy")}>{copiedId === message.id ? <Check size={13} /> : <Copy size={13} />}</button>}{message.role === "assistant" ? <div className="chat-markdown"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{ a: (props) => <a {...props} target="_blank" rel="noreferrer" /> }}>{message.content}</ReactMarkdown></div> : <p>{message.content}</p>}{renderActions(message)}</div></article>) : <div className="assistant-empty"><Sparkles size={26} /><h3>{t("assistantEmpty")}</h3><p>{t("assistantEmptyHint")}</p><div className="assistant-suggestions"><button onClick={() => send(t("summarizeWork"))}>{t("summarizeWork")}</button><button onClick={() => send(t("todayFocus"))}>{t("todayFocus")}</button><button onClick={() => send(t("createTaskExample"))}>{t("createTaskExample")}</button></div></div>}
          {chat.isPending && <div className="chat-thinking"><i /><i /><i /><span>{t("thinking")}</span></div>}
        </div>
        <form className="assistant-composer" onSubmit={(event) => { event.preventDefault(); send(); }}><textarea value={input} onChange={(event) => setInput(event.target.value)} placeholder={t("chatPlaceholder")} rows={2} maxLength={4000} onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); send(); } }} /><button className="button primary" disabled={!input.trim() || chat.isPending || !models.length} type="submit" aria-label={t("send")}><Send size={17} /></button></form>
      </>}
      {!settingsOpen && sessionListOpen && <div className="session-popover" data-testid="session-popover">
        <div className="session-popover-header">
          <b>{t("sessionList")}</b>
          <div className="session-popover-actions">
            <button type="button" className="button secondary" data-testid="popover-new-session" onClick={startNewSessionDraft}>{t("newSession")}</button>
            <button type="button" className="icon-button small" data-testid="session-popover-close" onClick={() => setSessionListOpen(false)} aria-label={t("close")}><X size={15} /></button>
          </div>
        </div>
        <div className="session-list" role="list">
          {sessions.map((session) => {
            if (renamingId === session.id) return <div className="session-row" key={session.id}>
              <div className="session-row-inline">
                <input data-testid="rename-session-input" autoFocus maxLength={60} value={renameDraft} onChange={(event) => setRenameDraft(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); submitRename(session.id); } else if (event.key === "Escape") { setRenamingId(null); } }} />
                <div className="session-inline-buttons">
                  <button type="button" data-testid="confirm-rename-session" onClick={() => submitRename(session.id)}>{t("confirm")}</button>
                  <button type="button" data-testid="cancel-rename-session" onClick={() => setRenamingId(null)}>{t("cancel")}</button>
                </div>
              </div>
            </div>;
            if (confirmingSessionId === session.id) return <div className="session-row" key={session.id}>
              <div className="session-row-inline">
                <span>{t("deleteSessionConfirmHint")}</span>
                <div className="session-inline-buttons">
                  <button type="button" className="text-danger" data-testid="confirm-delete-session" onClick={() => submitDelete(session.id)}>{t("confirm")}</button>
                  <button type="button" data-testid="cancel-delete-session" onClick={() => setConfirmingSessionId(null)}>{t("cancel")}</button>
                </div>
              </div>
            </div>;
            return <div className={`session-row ${session.id === activeSessionId ? "active" : ""}`} key={session.id} aria-current={session.id === activeSessionId ? "true" : undefined}>
              <button type="button" className="session-row-main" data-session-id={session.id} onClick={() => selectSession(session.id)}>
                <span>{session.title}</span>
                <small>{formatSessionTime(session.updatedAt)}</small>
              </button>
              <div className="session-row-actions">
                <button type="button" className="icon-button small" data-testid={"rename-session-" + session.id} title={t("renameSession")} aria-label={t("renameSession")} onClick={() => { setRenamingId(session.id); setRenameDraft(session.title); setConfirmingSessionId(null); setSessionError(""); }}><Pencil size={14} /></button>
                <button type="button" className="icon-button small user-delete" data-testid={"delete-session-" + session.id} title={t("deleteSession")} aria-label={t("deleteSession")} onClick={() => { setConfirmingSessionId(session.id); setRenamingId(null); setSessionError(""); }}><Trash2 size={14} /></button>
              </div>
            </div>;
          })}
        </div>
        {sessionError && <p className="form-error" role="alert">{sessionError}</p>}
      </div>}
    </aside>
  </div>;
}

function formatSessionTime(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
