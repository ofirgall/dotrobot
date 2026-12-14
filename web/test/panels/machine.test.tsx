import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { answer, FakeSocket, rebindEvents, report, settle, settleMounted } from "../app-helpers.ts";

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;

const FACTS = report("dots/facts@1", {
  arch: "x86_64",
  facts: {
    hostname: { value: "box", source: "detected" },
    os: { value: "linux", source: "detected", detail: "from /etc/os-release" },
    gui: { value: false, source: "overridden" },
  },
  platform_chain: ["linux", "debian"],
  tags: ["work", "server"],
  skipped: [
    { kind: "bundle", name: "desktop", reason: "needs tag gui" },
    { kind: "package", name: "karabiner", reason: "macOS only" },
  ],
});
const STATUS = report("dots/status@1", {
  view: "all", attention: 0, counts: {}, items: [], unselected: [], header: { machine: "box" },
  bundles: [
    { name: "base", path: "bundles/base.toml", description: null, applies: true, reason: "", included_by: [], includes: [], packages: [] },
    { name: "desktop", path: "bundles/desktop.toml", description: null, applies: false, reason: "needs tag gui", included_by: [], includes: [], packages: [] },
  ],
});
let facts = FACTS;

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (_url: string, init: RequestInit) => {
    const argv = JSON.parse(String(init.body)).argv as string[];
    const r = argv[0] === "facts" ? facts : argv[0] === "status" ? STATUS : report(`dots/${argv[0]}@1`, {});
    return new Response(JSON.stringify(answer(argv, r)));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
});
afterAll(async () => {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
});
beforeEach(() => { facts = FACTS; });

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
const items = (sec: Element | null) => [...(sec?.querySelectorAll("li.row") ?? [])];

describe("Machine view", () => {
  test("name, platform chain, tags, facts with sources", async () => {
    const { root, dispose } = await mount("/machine");
    expect(root.querySelector("main h1")!.textContent).toContain("box");
    expect(section(root, "Platform chain")!.textContent).toContain("linux › debian");
    expect(items(section(root, "Tags")).map((r) => r.textContent)).toEqual(["work", "server"]);
    const f = items(section(root, "Facts")).map((r) => r.textContent);
    expect(f.some((t) => t!.includes("os") && t!.includes("linux") && t!.includes("detected") && t!.includes("from /etc/os-release"))).toBe(true);
    expect(f.some((t) => t!.includes("gui") && t!.includes("false") && t!.includes("overridden"))).toBe(true);
    dispose();
  });
  test("bundles active, skipped bundle with its reason, skipped package, all linked", async () => {
    const { root, dispose } = await mount("/machine");
    expect(items(section(root, "Bundles active here")).map((r) => r.textContent)).toEqual(["base"]);
    const sb = items(section(root, "Bundles skipped"));
    expect(sb).toHaveLength(1);
    expect(sb[0]!.textContent).toContain("desktop");
    expect(sb[0]!.textContent).toContain("needs tag gui");
    expect(sb[0]!.querySelector("a")!.getAttribute("href")).toBe("/bundles/desktop");
    const sp = items(section(root, "Packages skipped"));
    expect(sp[0]!.textContent).toContain("macOS only");
    expect(sp[0]!.querySelector("a")!.getAttribute("href")).toBe("/packages/karabiner");
    dispose();
  });
  test("a failed facts report shows the error", async () => {
    facts = report("dots/facts@1", {}, { ok: false, errors: [{ code: "no-repo", message: "No repo here", hint: "", provenance: [] }] });
    const { root, dispose } = await mount("/machine");
    expect(root.querySelector("main .error-sentence")!.textContent).toContain("No repo here");
    dispose();
  });
  test("attention is 0 even with skipped items", async () => {
    const { attention } = await import("../../app/panels/machine/attention.ts");
    expect(attention(STATUS.data as any)).toBe(0);
  });
});
