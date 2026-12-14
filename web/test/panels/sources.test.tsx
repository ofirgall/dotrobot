import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, rebindEvents, report, settle, settleMounted } from "../app-helpers.ts";

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;

const src = (name: string, behind: number | null, extra: any = {}) => ({
  name, alias: name, url: `https://example.com/${name}.git`, behind, changed: 0, checked_at: null, detail: null,
  follow: "main", head: "abc123", imports: [], items: [], kind: "https", pull_blockers: [], rev: "def456",
  scripts: null, state: "ok", trust: null, ...extra,
});
const SOURCES = report("dots/sources@1", {
  offline: false, refreshed: false,
  sources: [
    src("team", 3, { items: [{ kind: "package", name: "ripgrep", change: "changed", item: "ripgrep" }, { kind: "bundle", name: "dev", change: "same", item: "dev" }], pull_blockers: [{ code: "dirty", message: "local edits would be overwritten" }] }),
    src("fresh", 0),
    src("far", null, { state: "unreachable" }),
  ],
  copies: [{ key: "k", kind: "package", name: "fd", path: "p", url: "https://example.com/fd.git", behind: 1, moved: true, state: "stale", rev: "r", head: null, checked_at: null, removed_upstream: null }],
});
let sources: any = SOURCES;

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (_url: string, init: RequestInit) => {
    const argv = JSON.parse(String(init.body)).argv as string[];
    const r = argv[0] === "sources" ? sources : report("dots/status@1", { view: "all", attention: 0, counts: {}, items: [], unselected: [], bundles: [] });
    return new Response(JSON.stringify(answer(argv, r)));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
});
afterAll(async () => {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
});
beforeEach(() => { sources = SOURCES; });

async function mount(path: string) {
  const { createMemoryHistory, MemoryRouter } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../../app/lib/token.ts");
  const { client } = await import("../../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../../app/shell/Shell.tsx");
  await rebindEvents();
  initToken();
  client.stop();
  client.start();
  FakeSocket.all.at(-1)!.open();
  const history = createMemoryHistory();
  history.set({ value: path });
  const root = document.createElement("div");
  document.body.append(root);
  const dispose = render(() => <MemoryRouter root={Shell} history={history}>{panelRoutes()}</MemoryRouter>, root);
  await settleMounted(root);
  for (let i = 0; i < 4; i++) await settle();
  return { root, dispose };
}
const section = (root: Element, title: string) => root.querySelector(`main section[aria-label="${title}"]`);
const rows = (sec: Element | null) => [...(sec?.querySelectorAll("li.row") ?? [])];

describe("Sources view", () => {
  test("sources and copies with how far behind each is", async () => {
    const { root, dispose } = await mount("/sources");
    const s = rows(section(root, "Sources"));
    expect(s).toHaveLength(3);
    expect(s[0]!.textContent).toContain("3 commits behind");
    expect(s[0]!.textContent).toContain("ok");
    expect(s[0]!.querySelector("a")!.getAttribute("href")).toBe("/sources/team");
    expect(s[1]!.textContent).toContain("up to date");
    expect(s[2]!.textContent).toContain("behind unknown");
    expect(s[2]!.textContent).toContain("unreachable"); // plain text: not in the state vocabulary
    expect(s[2]!.querySelector(".state")).toBeNull();
    const c = rows(section(root, "Copies"));
    expect(c[0]!.textContent).toContain("1 commit behind");
    expect(c[0]!.textContent).toContain("moved");
    expect(c[0]!.querySelector(".state")).not.toBeNull();
    dispose();
  });
  test("not-implemented says sharing is not available yet", async () => {
    sources = report("dots/sources@1", {}, { ok: false, errors: [{ code: "not-implemented", message: "later", hint: "", provenance: [] }] });
    const { root, dispose } = await mount("/sources");
    expect(root.querySelector("main")!.textContent).toContain("Sharing is not available yet.");
    dispose();
  });
  test("/sources/<name> deep link shows details, items and pull blockers", async () => {
    const { root, dispose } = await mount("/sources/team");
    const m = root.querySelector("main")!.textContent!;
    expect(m).toContain("https://example.com/team.git");
    expect(m).toContain("3 commits behind");
    expect(m).toContain("main");
    expect(m).toContain("abc123");
    expect(rows(section(root, "Items")).map((r) => r.querySelector("a")!.getAttribute("href"))).toEqual(["/packages/ripgrep", "/bundles/dev"]);
    expect(rows(section(root, "Pull blockers"))[0]!.textContent).toContain("local edits would be overwritten");
    dispose();
  });
  test("unknown source name says no such source", async () => {
    const { root, dispose } = await mount("/sources/nope");
    expect(root.querySelector("main")!.textContent).toContain("no such source");
    dispose();
  });
  test("attention is 0", async () => {
    const { attention } = await import("../../app/panels/sources/attention.ts");
    expect(attention({} as any)).toBe(0);
  });
});
