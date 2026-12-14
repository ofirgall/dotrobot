import { useLocation } from "@solidjs/router";
import { createMemo, Show } from "solid-js";
import SourceList from "./SourceList.tsx";
import SourcePage from "./SourcePage.tsx";

/** Sources: the list at `/sources`, one source's page at `/sources/<name>`. */
export default function SourcesPanel() {
  const location = useLocation();
  const name = createMemo(() => {
    const rest = location.pathname.replace(/^\/sources\/?/, "").split("/")[0] ?? "";
    try {
      return decodeURIComponent(rest);
    } catch {
      return rest;
    }
  });
  return (
    <Show when={name()} keyed fallback={<SourceList />}>
      {(n) => <SourcePage name={n} />}
    </Show>
  );
}
