import { ParentComponent, createSignal, onMount } from "solid-js";
import { A } from "@solidjs/router";
import { api } from "./api";
import { ChatHistory } from "./ChatHistory";
import { LlmMonitor } from "./LlmMonitor";
import { SystemMonitor } from "./SystemMonitor";

export const App: ParentComponent = (props) => {
  const [health, setHealth] = createSignal("…");
  const [db, setDb] = createSignal("…");

  onMount(async () => {
    try {
      await api.health();
      setHealth("ok");
    } catch {
      setHealth("down");
    }
    try {
      const r = await api.ready();
      setDb(r.db);
    } catch {
      setDb("down");
    }
  });

  return (
    <div class="layout">
      <aside class="sidebar">
        <div class="brand">
          Lu<span>ma</span>
        </div>
        <nav class="nav">
          <A href="/" end>Chat</A>
          <A href="/voice">Voice</A>
          <A href="/settings">Settings</A>
        </nav>
        <ChatHistory />
        <div class="sidebar-stats">
          <LlmMonitor />
          <SystemMonitor compact />
        </div>
        <div class="sidebar-status muted">
          <div>api: {health()}</div>
          <div>db: {db()}</div>
        </div>
      </aside>
      <main class="content">{props.children}</main>
    </div>
  );
};
