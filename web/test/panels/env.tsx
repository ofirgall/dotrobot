// A fake server for panel tests: canned query answers, recorded runs and edits, and a mount of the
// whole app in happy-dom (as test/app.test.tsx does).
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { answer, FakeSocket, report, settle } from "../app-helpers.ts";

export { report, settle };

export const env = {
  /** Canned reports by `argv.join(" ")`. */
  reports: new Map<string, ReturnType<typeof report>>(),
  runs: [] as string[][],
  edits: [] as { target: string }[],
  queries: [] as string[][],
  /** Exit code the next runs finish with. */
  exit: 0,
  reset() {
    this.reports.clear();
    this.runs = [];
    this.edits = [];
    this.queries = [];
    this.exit = 0;
  },
};

/** Run ids stay unique across test files: the client singleton remembers the last one. */
let counter = 0;

const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;

export async function install() {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  // Solid binds its delegated listeners to the document that existed when a panel was first
  // imported (another test file's window): bind them to this one too.
  const { delegateEvents } = await import("solid-js/web");
  delegateEvents(["click", "input", "keydown"]);
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status });
    if (url.endsWith("/api/health")) return json({ version: "test", dots: "dots", editDefault: "here" });
    const body = JSON.parse(String(init.body));
    if (url.endsWith("/api/run")) {
      env.runs.push(body.argv);
      const runId = `run${++counter}`;
      FakeSocket.all.at(-1)?.send({ type: "run", runId, phase: "started", argv: body.argv });
      FakeSocket.all.at(-1)?.send({
        type: "run", runId, phase: "finished", exit: env.exit,
        report: report("dots/x@1", {}, { ok: env.exit === 0 }),
      });
      return json({ runId });
    }
    if (url.endsWith("/api/edit/open")) {
      env.edits.push(body);
      return json({ path: "/p/file", created: false });
    }
    const argv = body.argv as string[];
    env.queries.push(argv);
    const r = env.reports.get(argv.join(" ")) ?? report(`dots/${argv[0]}@1`, {});
    return json(answer(argv, r));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
}

export async function uninstall() {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
}

export async function mount(path: string) {
  const { createMemoryHistory, MemoryRouter } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../../app/lib/token.ts");
  const { client } = await import("../../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../../app/shell/Shell.tsx");
  initToken();
  client.stop();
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
  for (let i = 0; i < 4; i++) await settle();
  return { root, history, client, dispose };
}

export const button = (root: Element, text: string) =>
  [...root.querySelectorAll("button")].find((b) => b.textContent!.replace(/\s+/g, " ").trim().includes(text)) as HTMLButtonElement | undefined;

export async function click(el: Element | undefined) {
  if (!el) throw new Error("nothing to click");
  el.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  for (let i = 0; i < 4; i++) await settle();
}
