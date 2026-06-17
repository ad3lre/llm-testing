import { Component, For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { A, useLocation, useNavigate } from "@solidjs/router";
import { api, type ChatSession } from "./api";

const CHAT_UPDATED = "luma:chat-updated";
const CHAT_RESET = "luma:chat-reset";
const PREVIEW_LIMIT = 3;

export function notifyChatUpdated() {
  window.dispatchEvent(new Event(CHAT_UPDATED));
}

export function requestNewChat() {
  window.dispatchEvent(new Event(CHAT_RESET));
}

function sessionLabel(s: ChatSession): string {
  if (s.title?.trim()) return s.title.trim();
  if (s.preview?.trim()) return s.preview.trim();
  return "New chat";
}

export const ChatHistory: Component = () => {
  const location = useLocation();
  const navigate = useNavigate();
  const [sessions, setSessions] = createSignal<ChatSession[]>([]);
  const [loading, setLoading] = createSignal(true);
  const [expanded, setExpanded] = createSignal(false);

  const visibleSessions = () => {
    const all = sessions();
    if (expanded() || all.length <= PREVIEW_LIMIT) return all;
    return all.slice(0, PREVIEW_LIMIT);
  };

  const hiddenCount = () => Math.max(0, sessions().length - PREVIEW_LIMIT);

  const refresh = async () => {
    try {
      const r = await api.listChatSessions();
      setSessions(r.sessions);
    } catch {
      /* sidebar stays quiet on failure */
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    void refresh();
    const onUpdate = () => void refresh();
    window.addEventListener(CHAT_UPDATED, onUpdate);
    onCleanup(() => window.removeEventListener(CHAT_UPDATED, onUpdate));
  });

  const activeId = () => {
    const m = location.pathname.match(/^\/c\/([^/]+)/);
    return m?.[1] ?? null;
  };

  const deleteSession = async (id: string, e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    try {
      await api.deleteChatSession(id);
      setSessions((prev) => prev.filter((s) => s.id !== id));
      if (activeId() === id) {
        requestNewChat();
        navigate("/", { replace: true });
      }
    } catch {
      /* ignore */
    }
  };

  return (
    <div class="chat-history">
      <div class="chat-history-head">
        <span class="chat-history-label">History</span>
        <A href="/" class="chat-history-new" onClick={() => requestNewChat()}>+ New</A>
      </div>
      <Show when={!loading()} fallback={<div class="chat-history-empty muted">Loading…</div>}>
        <Show
          when={sessions().length > 0}
          fallback={<div class="chat-history-empty muted">No chats yet</div>}
        >
          <ul class="chat-history-list">
            <For each={visibleSessions()}>
              {(s) => (
                <li>
                  <A
                    href={`/c/${s.id}`}
                    class="chat-history-item"
                    classList={{ active: activeId() === s.id }}
                  >
                    <span class="chat-history-title">{sessionLabel(s)}</span>
                    <button
                      type="button"
                      class="chat-history-delete"
                      title="Delete"
                      onClick={(e) => deleteSession(s.id, e)}
                    >
                      ×
                    </button>
                  </A>
                </li>
              )}
            </For>
          </ul>
          <Show when={hiddenCount() > 0}>
            <button
              type="button"
              class="chat-history-more secondary"
              onClick={() => setExpanded((v) => !v)}
            >
              {expanded() ? "See less" : `See more (${hiddenCount()})`}
            </button>
          </Show>
        </Show>
      </Show>
    </div>
  );
};
