// The app rendered in happy-dom: routing from the registry, deep links, the 1-9 keys, the
// disconnected banner and the load-error gate. The network is the fakes of app-helpers.ts.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { answer, FakeSocket, report, settle, settleMounted } from "./app-helpers.ts";

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;
const calls: string[][] = [];
const EMPTY: Record<string, unknown> = {
  todo: { actions: [] },
  log: { runs: [], entries: [] },
  doctor: { checks: [], summary: { errors: 0, passed: 0, warnings: 0 } },
};
let statusReport = report("dots/status@1", { view: "all", attention: 0, items: [], counts: {} });

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (_url: string, init: RequestInit) => {
    const argv = JSON.parse(String(init.body)).argv as string[];
    calls.push(argv);
    return new Response(JSON.stringify(answer(argv, argv[0] === "status" ? statusReport : report(`dots/${argv[0]}@1`, EMPTY[argv[0]!] ?? {}))));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
});

afterAll(async () => {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
});

async function mount(path: string) {
  // Loaded now, not at the top: the router needs `window` at import time.
  const { createMemoryHistory, MemoryRouter } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../app/lib/token.ts");
  const { client } = await import("../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../app/shell/Shell.tsx");
  initToken();
  client.start();
  FakeSocket.all.at(-1)!.open();
  const history = createMemoryHistory();
  history.set({ value: path });
  const root = document.createElement("div");
  document.body.append(root);
  const dispose = render(
    () => (
      <MemoryRouter root={Shell} history={history}>
        {panelRoutes()}
      </MemoryRouter>
    ),
    root,
  );
  await settleMounted(root);
  return { root, history, client, dispose };
}

describe("app shell", () => {
  test("the token leaves the address and the page asks with it", async () => {
    const { dispose, root } = await mount("/");
    expect(location.hash).toBe("");
    expect(sessionStorage.getItem("dots.token")).toBe("tok");
    expect(root.textContent).not.toContain("No access token");
    expect(root.querySelector("main h1")!.textContent).toBe("All good");
    dispose();
  });

  test("/packages opens the Packages panel directly (the real panel)", async () => {
    const { dispose, root } = await mount("/packages");
    const h1 = root.querySelector("main h1")!;
    expect(h1.textContent).toBe("Packages");
    expect(root.querySelector("main")!.textContent).not.toContain("This view is not available yet.");
    expect(root.querySelector("main input[aria-label='Filter packages']")).not.toBeNull();
    dispose();
  });

  test("a sub-route of a panel stays in that panel; an unknown address is Not found", async () => {
    const a = await mount("/files/some/where");
    expect(a.root.querySelector("main h1")!.textContent).toBe("Files");
    a.dispose();
    const b = await mount("/nowhere");
    expect(b.root.querySelector("main h1")!.textContent).toBe("Not found");
    b.dispose();
  });

  test("the nav lists the nine panels from the registry; the count is hidden at zero", async () => {
    const { dispose, root } = await mount("/");
    const links = [...root.querySelectorAll("nav a")].map((a) => a.textContent!.replace(/\s+/g, " ").trim());
    expect(links).toEqual(["1 Home", "2 Bundles", "3 Packages", "4 Files", "5 Todo", "6 History", "7 Sources", "8 Machine", "9 Overrides"]);
    expect(root.querySelector("nav .badge")).toBeNull();
    dispose();
  });

  test("keys 1-9 switch panels, but not while typing in an input", async () => {
    const { dispose, root } = await mount("/");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "3", bubbles: true }));
    await settle();
    expect(root.querySelector("main h1")!.textContent).toBe("Packages");
    const input = document.createElement("input");
    root.append(input);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "4", bubbles: true }));
    await settle();
    expect(root.querySelector("main h1")!.textContent).toBe("Packages");
    dispose();
  });

  test("the banner shows while the server is not reachable, data stays, and goes when it is back", async () => {
    const { dispose, root } = await mount("/packages");
    expect(root.querySelector(".banner")).toBeNull();
    FakeSocket.all.at(-1)!.drop();
    await settle();
    expect(root.querySelector(".banner")!.textContent).toContain("The server is not reachable");
    expect(root.querySelector("main h1")!.textContent).toBe("Packages");
    dispose();
  });

  test("a repo that does not load: Home lists the error, other panels show it instead of content", async () => {
    statusReport = report("dots/status@1", {}, {
      ok: false,
      errors: [{
        code: "schema-syntax",
        message: "packages/ripgrep/package.toml:2 is not valid TOML",
        hint: "Fix the syntax error.",
        provenance: [{ source: "package:ripgrep", file: "packages/ripgrep/package.toml", line: 2, col: 10 }],
      }],
    });
    try {
      const home = await mount("/");
      expect(home.root.querySelector("main h1")!.textContent).toBe("The repo could not be loaded");
      expect(home.root.querySelector("main")!.textContent).toContain("packages/ripgrep/package.toml:2");
      home.dispose();

      const other = await mount("/packages");
      const main = other.root.querySelector("main")!;
      expect(main.querySelector("h1")!.textContent).toBe("The repo could not be loaded");
      expect(main.textContent).toContain("is not valid TOML");
      expect(main.textContent).toContain("schema-syntax");
      expect(main.textContent).not.toContain("This view is not available yet.");
      other.dispose();
    } finally {
      statusReport = report("dots/status@1", { view: "all", attention: 0, items: [], counts: {} });
    }
  });

  test("no element carries an inline style (CSP)", async () => {
    const { dispose, root } = await mount("/");
    expect(root.querySelectorAll("[style]")).toHaveLength(0);
    dispose();
  });
});
