import {
  Component,
  For,
  Index,
  Show,
  createEffect,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import { useNavigate, useLocation } from "@solidjs/router";
import { api, type ChatMessage, streamChat } from "../api";
import { notifyChatUpdated } from "../ChatHistory";
import { Markdown } from "../Markdown";
import { chatModelLabel } from "../models";

type WaitPhase = "connecting" | "searching" | "thinking" | "writing" | null;

const WEB_ACCESS_KEY = "luma:web-access";

export const Chat: Component = () => {
  const location = useLocation();
  const navigate = useNavigate();
  const [messages, setMessages] = createSignal<ChatMessage[]>([]);
  const [sessionId, setSessionId] = createSignal<string | null>(null);
  const [loadedSessionId, setLoadedSessionId] = createSignal<string | null>(null);
  const [input, setInput] = createSignal("");
  const [models, setModels] = createSignal<string[]>([]);
  const [model, setModel] = createSignal("");
  const [streaming, setStreaming] = createSignal(false);
  const [waitPhase, setWaitPhase] = createSignal<WaitPhase>(null);
  const [error, setError] = createSignal("");
  const [switchingModel, setSwitchingModel] = createSignal(false);
  const [loadingSession, setLoadingSession] = createSignal(false);
  const [webAccess, setWebAccess] = createSignal(
    localStorage.getItem(WEB_ACCESS_KEY) === "1",
  );

  let listRef: HTMLDivElement | undefined;
  let bottomRef: HTMLDivElement | undefined;
  let inputRef: HTMLTextAreaElement | undefined;
  let loadGen = 0;
  let thinkTimer: number | undefined;
  let stickToBottom = true;
  let pendingRouteId: string | null = null;

  const routeSessionId = () => {
    const m = location.pathname.match(/^\/c\/([^/]+)/);
    return m?.[1] ?? null;
  };

  const scrollToBottom = (force = false) => {
    if (!listRef) return;
    const el = listRef;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    const shouldFollow = force || streaming() || stickToBottom || distanceFromBottom < 120;
    if (!shouldFollow) return;

    const run = () => {
      if (!listRef) return;
      listRef.scrollTop = listRef.scrollHeight;
      bottomRef?.scrollIntoView({ block: "end", behavior: "auto" });
      stickToBottom = true;
    };
    requestAnimationFrame(() => requestAnimationFrame(run));
  };

  const onChatScroll = () => {
    if (!listRef || streaming()) return;
    const el = listRef;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    stickToBottom = distanceFromBottom < 120;
  };

  const clearThinkTimer = () => {
    if (thinkTimer !== undefined) {
      window.clearTimeout(thinkTimer);
      thinkTimer = undefined;
    }
  };

  const startWaitPhase = (phase: WaitPhase) => {
    setWaitPhase(phase);
    clearThinkTimer();
    if (phase === "connecting" || phase === "thinking" || phase === "searching") {
      thinkTimer = window.setTimeout(() => {
        setWaitPhase((p) =>
          p === "connecting" || p === "searching" || p === "thinking" ? "thinking" : p,
        );
      }, 2500);
    }
  };

  const resetChat = () => {
    if (streaming()) return;
    loadGen += 1;
    setLoadedSessionId(null);
    setSessionId(null);
    setMessages([]);
    setError("");
    setWaitPhase(null);
    setLoadingSession(false);
    stickToBottom = true;
    pendingRouteId = null;
    if (routeSessionId()) {
      navigate("/", { replace: true });
    }
    inputRef?.focus();
  };

  onMount(async () => {
    try {
      const r = await api.listChatModels();
      const names = r.models.map((m) => m.name);
      setModels(names);
      setModel(r.default || names[0] || "");
    } catch (e) {
      setError(String(e));
    }

    const onReset = () => resetChat();
    window.addEventListener("luma:chat-reset", onReset);
    onCleanup(() => window.removeEventListener("luma:chat-reset", onReset));
  });

  onCleanup(() => clearThinkTimer());

  createEffect(() => {
    location.pathname;
    const id = routeSessionId();

    if (!id) {
      if (
        !streaming() &&
        !sessionId() &&
        !loadedSessionId() &&
        messages().length === 0
      ) {
        setSessionId(null);
        setLoadedSessionId(null);
        setMessages([]);
        setLoadingSession(false);
      }
      setError("");
      return;
    }

    if (streaming()) {
      setSessionId(id);
      if (loadedSessionId() !== id) setLoadedSessionId(id);
      return;
    }

    // First message on a new chat: keep in-memory stream instead of refetching
    // (API may not have persisted the assistant turn yet).
    if (loadedSessionId() === id || (sessionId() === id && messages().length > 0)) {
      setSessionId(id);
      if (loadedSessionId() !== id) setLoadedSessionId(id);
      setLoadingSession(false);
      return;
    }

    const gen = ++loadGen;
    setLoadingSession(true);
    setSessionId(id);

    void api
      .getChatSession(id)
      .then((r) => {
        if (gen !== loadGen) return;
        const msgs = r.messages
          .filter((m) => m.role === "user" || m.role === "assistant")
          .map((m) => ({
            role: m.role as "user" | "assistant",
            content: m.content,
          }));
        setMessages((prev) => {
          if (sessionId() !== id || prev.length === 0) return msgs;
          const prevAssistant = prev.findLast((m) => m.role === "assistant")?.content ?? "";
          const apiAssistant = msgs.findLast((m) => m.role === "assistant")?.content ?? "";
          if (prevAssistant.length > apiAssistant.length) return prev;
          return msgs;
        });
        setLoadedSessionId(id);
        if (r.session.model) setModel(r.session.model);
        setError("");
      })
      .catch((e) => {
        if (gen !== loadGen) return;
        setError(String(e));
      })
      .finally(() => {
        if (gen === loadGen) setLoadingSession(false);
      });
  });

  createEffect(() => {
    messages();
    streaming();
    waitPhase();
    scrollToBottom();
  });

  const appendAssistantDelta = (delta: string) => {
    if (!delta) return;
    setWaitPhase("writing");
    if (pendingRouteId && !routeSessionId()) {
      navigate(`/c/${pendingRouteId}`, { replace: true });
      pendingRouteId = null;
    }
    setMessages((prev) => {
      const next = [...prev];
      const idx = next.findLastIndex((m) => m.role === "assistant");
      if (idx < 0) {
        next.push({ role: "assistant", content: delta });
        return next;
      }
      next[idx] = { ...next[idx], content: next[idx].content + delta };
      return next;
    });
    scrollToBottom(true);
  };

  const toggleWebAccess = () => {
    if (streaming()) return;
    setWebAccess((on) => {
      const next = !on;
      localStorage.setItem(WEB_ACCESS_KEY, next ? "1" : "0");
      return next;
    });
  };

  const send = async () => {
    const text = input().trim();
    if (!text || streaming()) return;

    setError("");
    clearThinkTimer();

    const userMsg: ChatMessage = { role: "user", content: text };
    const historyLenBefore = messages().length;
    setMessages((prev) => [...prev, userMsg, { role: "assistant", content: "" }]);
    setInput("");
    if (inputRef) inputRef.style.height = "auto";

    setStreaming(true);
    stickToBottom = true;
    pendingRouteId = null;
    startWaitPhase(webAccess() ? "searching" : "connecting");
    scrollToBottom(true);

    try {
      const newId = await streamChat(
        text,
        model(),
        sessionId() ?? routeSessionId(),
        (delta) => appendAssistantDelta(delta),
        (id) => {
          setSessionId(id);
          setLoadedSessionId(id);
          pendingRouteId = id;
          if (!routeSessionId()) {
            navigate(`/c/${id}`, { replace: true });
            pendingRouteId = null;
          }
          if (waitPhase() === "connecting" || waitPhase() === "searching") {
            startWaitPhase("thinking");
          }
        },
        webAccess(),
      );
      if (newId) {
        setSessionId(newId);
        setLoadedSessionId(newId);
      }
      notifyChatUpdated();
    } catch (e) {
      setError(String(e));
      setMessages((prev) => {
        const next = [...prev];
        if (next.length > historyLenBefore) {
          return next.slice(0, historyLenBefore);
        }
        return next;
      });
    } finally {
      setWaitPhase(null);
      clearThinkTimer();
      if (pendingRouteId && !routeSessionId()) {
        navigate(`/c/${pendingRouteId}`, { replace: true });
      }
      pendingRouteId = null;
      setStreaming(false);
      scrollToBottom(true);
      inputRef?.focus();
    }
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  };

  const onInput = (e: Event) => {
    const el = e.currentTarget as HTMLTextAreaElement;
    setInput(el.value);
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  };

  const newChat = () => {
    resetChat();
  };

  const onModelChange = async (next: string) => {
    if (next === model() || streaming()) return;
    setModel(next);
    setSwitchingModel(true);
    setError("");
    try {
      await api.selectChatModel(next);
    } catch (e) {
      setError(String(e));
    } finally {
      setSwitchingModel(false);
    }
  };

  const statusLabel = () => {
    switch (waitPhase()) {
      case "connecting":
        return "Sending…";
      case "searching":
        return "Searching web…";
      case "thinking":
        return "Waiting for model…";
      case "writing":
        return "Writing…";
      default:
        return null;
    }
  };

  const isPendingAssistant = (msg: ChatMessage, index: number) => {
    if (msg.role !== "assistant" || msg.content) return false;
    const isLast = index === messages().length - 1;
    return streaming() && isLast;
  };

  const waitHint = () => {
    if (waitPhase() === "searching") {
      return "Searching DuckDuckGo for relevant pages (no API key needed).";
    }
    if (waitPhase() === "thinking") {
      return "First reply can take a while if the model is loading onto GPU.";
    }
    if (waitPhase() === "connecting") {
      return "Connecting to local model…";
    }
    return null;
  };

  return (
    <div class="chat-page">
      <header class="chat-header">
        <div class="chat-header-left">
          <h1>Chat</h1>
          <button type="button" class="secondary chat-new" onClick={newChat} disabled={streaming()}>
            New chat
          </button>
        </div>
      </header>

      <div class="chat-body" ref={listRef} onScroll={onChatScroll}>
        <Show when={loadingSession() && !streaming()}>
          <div class="chat-empty muted">
            <span class="chat-dots" aria-hidden="true">
              <span />
              <span />
              <span />
            </span>
            Loading conversation…
          </div>
        </Show>
        <Show when={!loadingSession() && !streaming() && messages().length === 0}>
          <div class="chat-empty">
            <div class="chat-empty-icon">◈</div>
            <p>Ask anything — runs on your local AI.</p>
            <p class="muted">
              Llama 3.2 for speed, Qwen 2.5 for chat, DeepSeek R1 32B for strongest reasoning.
            </p>
          </div>
        </Show>
        <Index each={messages()}>
          {(msg, i) => (
            <div class={`chat-row ${msg().role}`}>
              <div class="chat-avatar">{msg().role === "user" ? "You" : "AI"}</div>
              <div
                class="chat-message"
                classList={{
                  pending: isPendingAssistant(msg(), i),
                  streaming:
                    streaming() &&
                    msg().role === "assistant" &&
                    i === messages().length - 1 &&
                    !!msg().content,
                }}
              >
                <Show
                  when={!isPendingAssistant(msg(), i)}
                  fallback={
                    <div class="chat-pending">
                      <span class="chat-dots" aria-hidden="true">
                        <span />
                        <span />
                        <span />
                      </span>
                      <span>{waitPhase() === "searching" ? "Searching" : waitPhase() === "connecting" ? "Sending" : "Thinking"}</span>
                    </div>
                  }
                >
                  <Show
                    when={msg().role === "assistant"}
                    fallback={<span class="chat-plain">{msg().content}</span>}
                  >
                    <Markdown
                      content={msg().content}
                      streaming={
                        streaming() &&
                        i === messages().length - 1 &&
                        !!msg().content
                      }
                    />
                  </Show>
                </Show>
              </div>
            </div>
          )}
        </Index>
        <div ref={bottomRef} class="chat-scroll-anchor" aria-hidden="true" />
      </div>

      <Show when={waitHint()}>
        {(hint) => <div class="chat-wait-hint muted">{hint()}</div>}
      </Show>

      <Show when={error()}>
        <div class="chat-error">{error()}</div>
      </Show>

      <footer class="chat-footer">
        <div class="chat-composer">
          <textarea
            ref={inputRef}
            rows={1}
            placeholder={streaming() ? "Waiting for reply…" : "Message…"}
            value={input()}
            onInput={onInput}
            onKeyDown={onKeyDown}
            disabled={streaming() || loadingSession()}
          />
          <div class="chat-composer-bar">
            <div class="chat-composer-tools">
              <select
                id="model-select"
                class="chat-model-select"
                value={model()}
                onChange={(e) => void onModelChange(e.currentTarget.value)}
                disabled={streaming() || switchingModel()}
                title="Model"
              >
                <For each={models()}>
                  {(m) => <option value={m}>{chatModelLabel(m)}</option>}
                </For>
              </select>
              <button
                type="button"
                class={`chat-web-toggle ${webAccess() ? "on" : "off"}`}
                onClick={toggleWebAccess}
                disabled={streaming()}
                aria-pressed={webAccess()}
                title={
                  webAccess()
                    ? "Web access on — searches the web with Tavily before replying"
                    : "Web access off — click to search the web"
                }
              >
                {webAccess() ? "🌐 Web on" : "🌐 Web off"}
              </button>
              <Show when={statusLabel()}>
                {(label) => <span class="chat-status">{label()}</span>}
              </Show>
            </div>
            <button
              type="button"
              class="chat-send"
              onClick={send}
              disabled={streaming() || loadingSession() || !input().trim()}
            >
              {streaming() ? "…" : "Send"}
            </button>
          </div>
        </div>
        <p class="chat-hint muted">Enter to send · Shift+Enter for newline</p>
      </footer>
    </div>
  );
};
