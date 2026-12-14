import { useLocation } from "@solidjs/router";
import { createMemo, Show } from "solid-js";
import BundleList from "./BundleList.tsx";
import BundlePage from "./BundlePage.tsx";

/** Bundles: the list at `/bundles`, one bundle's page at `/bundles/<name>`. */
export default function BundlesPanel() {
  const location = useLocation();
  const name = createMemo(() => {
    const rest = location.pathname.replace(/^\/bundles\/?/, "").split("/")[0] ?? "";
    try {
      return decodeURIComponent(rest);
    } catch {
      return rest;
    }
  });
  return (
    <Show when={name()} keyed fallback={<BundleList />}>
      {(n) => <BundlePage name={n} />}
    </Show>
  );
}
