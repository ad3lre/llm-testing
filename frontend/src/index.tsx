import { render } from "solid-js/web";
import { Router, Route } from "@solidjs/router";
import "./styles.css";
import { App } from "./App";
import { Chat } from "./pages/Chat";
import { Dashboard } from "./pages/Dashboard";
import { CallDetail } from "./pages/CallDetail";
import { Settings } from "./pages/Settings";

render(
  () => (
    <Router root={App}>
      {/* Single route keeps Chat mounted when navigating / → /c/:id during streaming */}
      <Route path={["/", "/chat", "/c/:id"]} component={Chat} />
      <Route path="/voice" component={Dashboard} />
      <Route path="/calls/:id" component={CallDetail} />
      <Route path="/settings" component={Settings} />
    </Router>
  ),
  document.getElementById("root")!,
);
