import { useEffect, useRef, useState } from "react";
import { Check, Pencil, Plus, Star, Trash2, X } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { usePreferences } from "@/providers/preferences";
import { openExternal } from "@/lib/openExternal";
import { useRpcMutation } from "@/services/rpc";
export type AuthMode = "oauth" | "apiKey";
export type AssistantModelConfig = { id: string; provider: "kimi" | "minimax"; name: string; baseUrl: string; model: string; isDefault: boolean; createdAt: string; authMethod?: AuthMode };
type FormState = { id?: string; provider: "kimi" | "minimax"; authMethod: AuthMode; name: string; baseUrl: string; model: string; apiKey: string; oauthSessionId?: string };
type SaveModelInput = { id?: string; provider: "kimi" | "minimax"; name: string; baseUrl: string; model: string; apiKey?: string; authMethod?: AuthMode; oauthSessionId?: string };
type AvailableModel = { id: string; displayName?: string | null };
type AvailableResult = { models: AvailableModel[]; defaultModelId?: string | null; fallback?: boolean };
type AvailableInput = { id?: string; provider: "kimi" | "minimax"; baseUrl: string; apiKey?: string; authMethod?: AuthMode; oauthSessionId?: string };
type OAuthStartResult = { sessionId: string; userCode: string; verificationUri: string; verificationUriComplete: string; expiresIn: number; interval: number };
type OAuthPollResult = { status: "pending" | "success" | "denied" | "expired"; interval: number };
const defaultBaseUrl = (provider: "kimi" | "minimax", authMethod: AuthMode): string => {
  if (provider === "minimax") return "https://api.minimax.cn/v1";
  return authMethod === "oauth" ? "https://api.kimi.com/coding/v1" : "https://api.moonshot.cn/v1";
};
const fresh = (): FormState => ({
  provider: "kimi",
  authMethod: "oauth",
  name: "Kimi",
  baseUrl: defaultBaseUrl("kimi", "oauth"),
  model: "",
  apiKey: "",
});
const modelsKey = ["rpc", "assistant.models.list", "{}"];

export default function AssistantSettings({ models, onDone }: { models: AssistantModelConfig[]; onDone: () => void }) {
  const { t } = usePreferences();
  const queryClient = useQueryClient();
  const [form, setForm] = useState<FormState | null>(null);
  const [available, setAvailable] = useState<AvailableModel[]>([]);
  const [loaded, setLoaded] = useState("");
  const [error, setError] = useState("");
  const [confirming, setConfirming] = useState<string | null>(null);
  const [oauthPhase, setOauthPhase] = useState<"idle" | "pending" | "success" | "error">("idle");
  const [oauthSession, setOauthSession] = useState<OAuthStartResult | null>(null);
  const [copied, setCopied] = useState(false);
  const [suggestionsOpen, setSuggestionsOpen] = useState(false);
  const [filterActive, setFilterActive] = useState(false);
  const modelInputRef = useRef<HTMLDivElement>(null);
  const pollCancelRef = useRef(false);
  const onSuccess = (data: AssistantModelConfig[]) => {
    queryClient.setQueryData(modelsKey, data);
    setForm(null);
    setError("");
  };
  const save = useRpcMutation<SaveModelInput, AssistantModelConfig[]>("assistant.models.save");
  const remove = useRpcMutation<{ id: string }, AssistantModelConfig[]>("assistant.models.delete");
  const setDefault = useRpcMutation<{ id: string }, AssistantModelConfig[]>("assistant.models.setDefault");
  const availableMutation = useRpcMutation<AvailableInput, AvailableResult>("assistant.models.available");
  const oauthStart = useRpcMutation<{ baseUrl: string }, OAuthStartResult>("assistant.kimi.oauth.start");
  const oauthPoll = useRpcMutation<{ sessionId: string }, OAuthPollResult>("assistant.kimi.oauth.poll");

  useEffect(() => () => { pollCancelRef.current = true; }, []);

  useEffect(() => {
    const onDocMouseDown = (event: MouseEvent) => {
      if (modelInputRef.current && !modelInputRef.current.contains(event.target as Node)) {
        setSuggestionsOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    return () => document.removeEventListener("mousedown", onDocMouseDown);
  }, []);

  const filteredSuggestions = form
    ? available.filter((item) => !filterActive || item.id.toLowerCase().includes(form.model.trim().toLowerCase()))
    : [];

  const loadModels = async (current: FormState, sessionIdOverride?: string) => {
    setError("");
    setLoaded("");
    try {
      const input: AvailableInput = { provider: current.provider, baseUrl: current.baseUrl };
      if (current.id) input.id = current.id;
      if (current.apiKey) input.apiKey = current.apiKey;
      if (current.provider === "kimi") input.authMethod = current.authMethod;
      const sid = sessionIdOverride ?? current.oauthSessionId;
      if (sid) input.oauthSessionId = sid;
      const result = await availableMutation.mutateAsync(input);
      setAvailable(result.models);
      setForm((latest) => latest ? { ...latest, model: result.models.some((model) => model.id === latest.model) ? latest.model : result.defaultModelId ?? result.models[0]?.id ?? "" } : latest);
      setLoaded(t("modelsLoaded", { count: result.models.length }));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const edit = (model: AssistantModelConfig) => {
    pollCancelRef.current = true;
    setOauthSession(null);
    setOauthPhase("idle");
    setAvailable([]);
    setLoaded("");
    setError("");
    setForm({
      id: model.id,
      provider: model.provider,
      authMethod: model.authMethod ?? (model.provider === "kimi" ? "oauth" : "apiKey"),
      name: model.name,
      baseUrl: model.baseUrl,
      model: model.model,
      apiKey: "",
    });
  };
  const changeProvider = (provider: "kimi" | "minimax") => {
    pollCancelRef.current = true;
    setOauthSession(null);
    setOauthPhase("idle");
    setAvailable([]);
    setLoaded("");
    setError("");
    setForm({
      provider,
      authMethod: provider === "kimi" ? "oauth" : "apiKey",
      name: provider === "kimi" ? "Kimi" : "MiniMax",
      baseUrl: defaultBaseUrl(provider, provider === "kimi" ? "oauth" : "apiKey"),
      model: "",
      apiKey: "",
    });
  };

  const changeAuthMethod = (authMethod: AuthMode) => {
    if (!form || form.provider !== "kimi") return;
    pollCancelRef.current = true;
    setOauthSession(null);
    setOauthPhase("idle");
    setAvailable([]);
    setLoaded("");
    setError("");
    setForm({ ...form, authMethod, baseUrl: defaultBaseUrl("kimi", authMethod), model: "", apiKey: "", oauthSessionId: undefined });
  };

  const changeRegion = (region: "cn" | "global") => {
    if (!form || form.provider !== "kimi") return;
    pollCancelRef.current = true;
    setOauthSession(null);
    setOauthPhase("idle");
    let baseUrl = defaultBaseUrl("kimi", form.authMethod);
    if (region === "global") {
      baseUrl = form.authMethod === "oauth" ? "https://api.kimi.ai/coding/v1" : "https://api.moonshot.ai/v1";
    }
    setForm({ ...form, baseUrl, oauthSessionId: undefined });
  };

  const startOAuthLogin = async () => {
    if (!form) return;
    const currentBaseUrl = form.baseUrl;
    pollCancelRef.current = false;
    setError("");
    setLoaded("");
    setOauthPhase("pending");
    try {
      const session = await oauthStart.mutateAsync({ baseUrl: currentBaseUrl });
      setOauthSession(session);
      void openExternal(session.verificationUriComplete || session.verificationUri);
      void runOAuthPolling(session.sessionId, session.interval, currentBaseUrl);
    } catch (reason) {
      setOauthPhase("error");
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };
  const runOAuthPolling = async (sessionId: string, initialInterval: number, baseUrl: string) => {
    let interval = initialInterval;
    while (!pollCancelRef.current) {
      await new Promise((resolve) => setTimeout(resolve, Math.max(0, interval) * 1000));
      if (pollCancelRef.current) return;
      let result: OAuthPollResult;
      try {
        result = await oauthPoll.mutateAsync({ sessionId });
      } catch (reason) {
        if (!pollCancelRef.current) {
          setOauthPhase("error");
          setError(reason instanceof Error ? reason.message : String(reason));
        }
        return;
      }
      if (pollCancelRef.current) return;
      if (result.status === "success") {
        setOauthPhase("success");
        setLoaded(t("kimiLoginDoneHint"));
        setForm((latest) => (latest ? { ...latest, oauthSessionId: sessionId } : latest));
        await loadModels({ ...fresh(), baseUrl, model: "", oauthSessionId: sessionId }, sessionId);
        return;
      }
      if (result.status === "denied" || result.status === "expired") {
        setOauthPhase("error");
        setError(t(result.status === "denied" ? "kimiLoginDeniedHint" : "kimiLoginExpiredHint"));
        return;
      }
      interval = result.interval || interval;
    }
  };

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    if (!form || !form.model.trim()) return;
    setError("");
    const existing = models.find((item) => item.id === form.id);
    if (form.provider === "kimi" && form.authMethod === "oauth" && !form.oauthSessionId && existing?.authMethod !== "oauth") {
      setError(t("kimiOAuthSignInRequired"));
      return;
    }
    const input: SaveModelInput = {
      provider: form.provider,
      name: form.name.trim() || `${form.provider === "kimi" ? "Kimi" : "MiniMax"} ${form.model}`,
      baseUrl: form.baseUrl,
      model: form.model.trim(),
    };
    if (form.id) input.id = form.id;
    if (form.apiKey) input.apiKey = form.apiKey;
    if (form.provider === "kimi") {
      input.authMethod = form.authMethod;
      if (form.oauthSessionId) input.oauthSessionId = form.oauthSessionId;
    }
    save.mutate(input, {
      onSuccess: (data) => { onSuccess(data); onDone(); },
      onError: (reason) => setError(reason.message),
    });
  };
  return <div className="assistant-settings">
    <div className="assistant-settings-list">{models.map((model) => (
      <article className="model-row" key={model.id}>
        <div>
          <span className={`model-provider ${model.provider}`}>{model.provider === "kimi" ? "Kimi" : "MiniMax"}</span>
          <b>{model.name}</b>
          <small>{model.provider === "kimi" ? `${(model.authMethod ?? "oauth") === "oauth" ? t("kimiAuthOAuth") : "API Key"} · ` : ""}{model.model}</small>
        </div>
        <div className="model-row-actions">
          {model.isDefault
            ? <span className="default-badge"><Check size={12} />{t("defaultModel")}</span>
            : <button className="icon-button small" onClick={() => setDefault.mutate({ id: model.id }, { onSuccess })} title={t("setDefault")}><Star size={14} /></button>}
          <button className="icon-button small" onClick={() => edit(model)} aria-label={t("editModel")}><Pencil size={14} /></button>
          <button className="icon-button small user-delete" onClick={() => setConfirming(model.id)} aria-label={t("delete")}><Trash2 size={14} /></button>
        </div>
        {confirming === model.id && <div className="model-delete-confirm">
          <span>{t("deleteConfirm")}</span>
          <button className="text-danger" onClick={() => { remove.mutate({ id: model.id }, { onSuccess, onError: (reason) => setError(reason.message) }); setConfirming(null); }}>{t("confirm")}</button>
          <button onClick={() => setConfirming(null)}>{t("cancel")}</button>
        </div>}
      </article>
    ))}</div>
    {!form && !models.length && <p className="assistant-no-models">{t("noModels")}</p>}
    {!form && <button className="button secondary add-model-button" onClick={() => { pollCancelRef.current = true; setOauthSession(null); setOauthPhase("idle"); setAvailable([]); setLoaded(""); setError(""); setForm(fresh()); }}><Plus size={15} />{t("addModel")}</button>}
    {form && <form className="model-form" onSubmit={submit}>
      <div className="model-form-title">
        <b>{form.id ? t("editModel") : t("addModel")}</b>
        {models.length > 0 && <button type="button" className="icon-button small" onClick={() => { pollCancelRef.current = true; setForm(null); }} aria-label={t("close")}><X size={15} /></button>}
      </div>
      <label><span>{t("modelProvider")}</span>
        <div className="segment-control two">{(["kimi", "minimax"] as const).map((provider) => (
          <button type="button" key={provider} className={form.provider === provider ? "active" : ""} onClick={() => changeProvider(provider)}>{provider === "kimi" ? "Kimi" : "MiniMax"}</button>
        ))}</div>
      </label>
      {form.provider === "kimi" ? <>
        <label><span>{t("kimiAuthMethodLabel")}</span>
          <div className="segment-control two">
            <button type="button" data-testid="kimi-auth-oauth" className={form.authMethod === "oauth" ? "active" : ""} onClick={() => changeAuthMethod("oauth")}>{t("kimiAuthOAuth")}</button>
            <button type="button" data-testid="kimi-auth-apiKey" className={form.authMethod === "apiKey" ? "active" : ""} onClick={() => changeAuthMethod("apiKey")}>API Key</button>
          </div>
        </label>
        <p className="model-provider-note">{t(form.authMethod === "oauth" ? "kimiOAuthNote" : "kimiApiKeyNote")}</p>
        <label><span>{t("kimiRegionLabel")}</span>
          <div className="segment-control two">
            <button type="button" data-testid="kimi-region-cn" className={form.baseUrl.includes("kimi.ai") || form.baseUrl.includes("moonshot.ai") ? "" : "active"} onClick={() => changeRegion("cn")}>{t("kimiRegionMainland")}</button>
            <button type="button" data-testid="kimi-region-global" className={form.baseUrl.includes("kimi.ai") || form.baseUrl.includes("moonshot.ai") ? "active" : ""} onClick={() => changeRegion("global")}>{t("kimiRegionGlobal")}</button>
          </div>
        </label>
        <label><span>{t("baseUrl")}</span>
          <input data-testid="base-url-input" required type="url" value={form.baseUrl} onChange={(event) => setForm({ ...form, baseUrl: event.target.value })} />
        </label>
        {form.authMethod === "oauth" ? <div className="kimi-oauth-box">
          <div className="kimi-oauth-actions">
            <button type="button" data-testid="kimi-oauth-start" className="button secondary" disabled={oauthPhase === "pending"} onClick={() => void startOAuthLogin()}>
              {oauthPhase === "pending" ? t("kimiOAuthStarting") : oauthPhase === "success" ? t("kimiRetryLogin") : t("signInKimi")}
            </button>
            {oauthPhase === "success" && <span className="security-message" role="status">{t("kimiSignedIn")}</span>}
          </div>
          {oauthSession && oauthPhase === "pending" && <>
            <p className="model-provider-note">{t("kimiLoginPendingHint", { code: oauthSession.userCode })}</p>
            <code data-testid="kimi-oauth-code" className="kimi-oauth-code">{oauthSession.userCode}</code>
            <div className="kimi-oauth-actions">
              <button type="button" className="button secondary" onClick={() => void openExternal(oauthSession.verificationUriComplete || oauthSession.verificationUri)}>{t("kimiAuthOpenPage")}</button>
              <button type="button" className="button secondary" onClick={() => { void navigator.clipboard?.writeText(oauthSession.verificationUriComplete || oauthSession.verificationUri); setCopied(true); }}>{copied ? t("kimiCopied") : t("kimiCopyLink")}</button>
            </div>
          </>}
        </div> : <label><span>{t("apiKey")}</span>
          <input data-testid="api-key-input" type="password" required={!form.id} value={form.apiKey} onChange={(event) => setForm({ ...form, apiKey: event.target.value })} placeholder={form.id ? t("optionalApiKey") : t("apiKeyPlaceholder")} autoComplete="off" />
        </label>}
      </> : <>
        <p className="model-provider-note">{t("minimaxKeyRequired")}</p>
        <label><span>{t("baseUrl")}</span>
          <input data-testid="base-url-input" required type="url" value={form.baseUrl} onChange={(event) => setForm({ ...form, baseUrl: event.target.value })} />
        </label>
        <label><span>{t("apiKey")}</span>
          <input data-testid="api-key-input" type="password" required={!form.id} value={form.apiKey} onChange={(event) => setForm({ ...form, apiKey: event.target.value })} placeholder={form.id ? t("optionalApiKey") : t("apiKeyPlaceholder")} autoComplete="off" />
        </label>
      </>}
      <label><span>{t("modelName")}</span>
        <input value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} placeholder={`${form.provider === "kimi" ? "Kimi" : "MiniMax"} ${form.model}`} maxLength={100} />
      </label>
      <label><span>{t("modelId")}</span>
        <div className="model-id-combobox" ref={modelInputRef}>
          <input
            data-testid="model-id-input"
            required
            autoComplete="off"
            value={form.model}
            onFocus={() => { if (available.length) { setFilterActive(false); setSuggestionsOpen(true); } }}
            onChange={(event) => { setForm({ ...form, model: event.target.value }); setFilterActive(true); setSuggestionsOpen(true); }}
            placeholder={form.provider === "kimi" ? t("kimiModelIdHint") : undefined}
          />
          {suggestionsOpen && filteredSuggestions.length > 0 && <div className="model-suggestions" role="listbox" data-testid="model-suggestions">
            {filteredSuggestions.map((item) => <button
              type="button"
              role="option"
              aria-selected={item.id === form.model}
              key={item.id}
              data-suggestion-id={item.id}
              className={item.id === form.model ? "active" : ""}
              onMouseDown={(event) => { event.preventDefault(); setForm({ ...form, model: item.id }); setFilterActive(false); setSuggestionsOpen(false); }}
            >
              <span>{item.displayName || item.id}</span>
              {item.displayName ? <small>{item.id}</small> : null}
            </button>)}
          </div>}
        </div>
      </label>
      <button type="button" className="button secondary" disabled={availableMutation.isPending} onClick={() => void loadModels(form)}>{availableMutation.isPending ? t("thinking") : t("loadModels")}</button>
      {loaded && <p className="security-message" role="status">{loaded}</p>}
      {error && <p className="form-error" role="alert">{error}</p>}
      <button className="button primary" disabled={save.isPending || !form.model} type="submit">{save.isPending ? t("thinking") : t("saveTestModel")}</button>
    </form>}
  </div>;
}
