import { useLocation } from "@solidjs/router";
import { createMemo, Show } from "solid-js";
import PackageList from "./PackageList.tsx";
import PackagePage from "./PackagePage.tsx";

/** Packages: the list at `/packages`, one package's page at `/packages/<name>`. */
export default function PackagesPanel() {
  const location = useLocation();
  const name = createMemo(() => {
    const rest = location.pathname.replace(/^\/packages\/?/, "").split("/")[0] ?? "";
    try {
      return decodeURIComponent(rest);
    } catch {
      return rest;
    }
  });
  return (
    <Show when={name()} keyed fallback={<PackageList />}>
      {(n) => <PackagePage name={n} />}
    </Show>
  );
}
