// The editor page and the Edit button in happy-dom, with scripted `/api/edit/*` answers (the
// fixtures of test/fixtures/edit) and a fake editor adapter; one test mounts the real CodeMirror.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { answer, FakeSocket, report, settle } from "./app-helpers.ts";

const fx = (n: string) => JSON.parse(readFileSync(join(import.meta.dir, "fixtures/edit", `${n}.json`), "utf8"));
const realFetch = globalThis.fetch;
const realSocket = globalThis.WebSocket;

type Req = { url: string; body: any };
let reqs: Req[] = [];
let reads: any[] = [];
let writes: (any | Promise<any>)[] = [];
let health: any = { version: "x", dots: "d", editDefault: "here" };
let openReply: { status: number; body: unknown } = { status: 200, body: { path: "/p/package.toml", created: false } };
const status = report("dots/status@1", { view: "all", attention: 0, items: [], counts: {} });

beforeAll(() => {
  GlobalRegistrator.register({ url: "http://127.0.0.1:1234/#t=tok" });
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const body = init.body ? JSON.parse(String(init.body)) : undefined;
    reqs.push({ url, body });
    const j = (b: unknown, s = 200) => new Response(JSON.stringify(b), { status: s });
    if (url === "/api/health") return j(health);
    if (url === "/api/edit/read") return j({ exit: 0, report: reads.length > 1 ? reads.shift() : reads[0] });
    if (url === "/api/edit/write") return j({ exit: 0, report: await writes.shift() });
    if (url === "/api/edit/open") return j(openReply.body, openReply.status);
    return j(answer(body.argv, status));
  }) as unknown as typeof fetch;
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
});
afterAll(async () => {
  await GlobalRegistrator.unregister();
  globalThis.fetch = realFetch;
  globalThis.WebSocket = realSocket;
});
beforeEach(() => {
  reqs = [];
  reads = [fx("read")];
  writes = [];
  health = { version: "x", dots: "d", editDefault: "here" };
});

function fakeEditor() {
  const f = {
    doc: "",
    opts: undefined as any,
    setDocs: [] as string[],
    problems: [] as any[],
    readOnly: false,
    destroyed: 0,
    type(text: string) {
      f.doc = text;
      f.opts.onChange(text);
    },
    factory: async (o: any) => {
      f.opts = o;
      f.doc = o.doc;
      f.readOnly = o.readOnly;
      return {
        getDoc: () => f.doc,
        setDoc: (t: string) => (f.doc = t, f.setDocs.push(t)),
        setReadOnly: (b: boolean) => (f.readOnly = b),
        setProblems: (l: any[]) => (f.problems = l),
        focus() {},
        destroy: () => f.destroyed++,
      };
    },
  };
  return f;
}
function fakeDiff() {
  const d = { calls: [] as string[][], destroyed: 0, factory: async (_p: HTMLElement, a: string, b: string) => (d.calls.push([a, b]), { destroy: () => d.destroyed++ }) };
  return d;
}

async function mount(path: string, opts: { editor?: ReturnType<typeof fakeEditor>; diff?: ReturnType<typeof fakeDiff>; real?: boolean } = {}) {
  const { createMemoryHistory, MemoryRouter, Route } = await import("@solidjs/router");
  const { render } = await import("solid-js/web");
  const { initToken } = await import("../app/lib/token.ts");
  const { client } = await import("../app/lib/api.ts");
  const { panelRoutes, Shell } = await import("../app/shell/Shell.tsx");
  const { EditPage } = await import("../app/edit/index.tsx");
  const { useParams } = await import("@solidjs/router");
  initToken();
  client.start();
  const sock = FakeSocket.all.at(-1)!;
  sock.open();
  const history = createMemoryHistory();
  history.set({ value: path });
  const root = document.createElement("div");
  document.body.append(root);
  const Fake = () => <EditPage target={useParams().target ?? ""} editor={opts.editor?.factory} diff={opts.diff?.factory} />;
  const dispose = render(
    () => (
      <MemoryRouter root={Shell} history={history}>
        {opts.real ? panelRoutes() : (
          <>
            <Route path="/edit/*target" component={Fake} />
            <Route path="*" component={() => <h1>Elsewhere</h1>} />
          </>
        )}
      </MemoryRouter>
    ),
    root,
  );
  await settle();
  await settle();
  const btn = (label: string) => [...root.querySelectorAll("button")].find((b) => b.textContent!.trim() === label) as HTMLButtonElement;
  return { root, history, client, dispose, sock, btn };
}
const writeCalls = () => reqs.filter((r) => r.url === "/api/edit/write").map((r) => r.body);
const readCalls = () => reqs.filter((r) => r.url === "/api/edit/read").length;
const press = (el: Element, init: KeyboardEventInit) => el.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));

describe("edit page", () => {
  test("deep link: the target (with : and /) is read and shown; Mod-s or Ctrl-s saves", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty:config/macos", { editor: ed });
    expect(reqs.find((r) => r.url === "/api/edit/read")!.body.target).toBe("ghostty:config/macos");
    expect(ed.doc).toBe(fx("read").data.content);
    writes = [fx("write-success")];
    ed.type("schema = 1\nname = \"ghostty\"\nbogus = 1\n");
    expect(t.root.textContent).toContain("Unsaved changes");
    const ev = new KeyboardEvent("keydown", { key: "s", metaKey: true, bubbles: true, cancelable: true });
    t.root.querySelector(".edit")!.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    await settle();
    expect(writeCalls()).toEqual([{ target: "ghostty:config/macos", content: ed.doc, expect: fx("read").data.sha }]);
    t.dispose();
  });

  test("save with a lint error: shown at its line with message and code; base moves to the new sha", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    writes = [fx("write-success"), fx("write-success")];
    ed.type("x\n");
    t.btn("Save").click();
    await settle();
    const li = t.root.querySelector(".problems li")!.textContent!;
    expect(li).toContain("line 3");
    expect(li).toContain("unknown key `bogus`");
    expect(li).toContain("schema-unknown-key");
    expect(ed.problems[0].line).toBe(3);
    expect(t.root.textContent).toContain("still does not load");
    expect(t.root.textContent).not.toContain("Unsaved changes");
    ed.type("y\n");
    t.btn("Save").click();
    await settle();
    expect(writeCalls()[1].expect).toBe(fx("write-success").data.sha);
    t.dispose();
  });

  test("save without problems says so", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    const ok = fx("write-success");
    ok.data = { ...ok.data, diagnostics: [], valid: true };
    writes = [ok];
    t.btn("Save").click();
    await settle();
    expect(t.root.querySelector(".edit-status")!.textContent).toContain("No problems");
    t.dispose();
  });

  test("a new file: scaffold, note, and the first save expects none", async () => {
    reads = [fx("read-missing-override")];
    const ed = fakeEditor();
    const t = await mount("/edit/pkg:ghostty", { editor: ed });
    expect(t.root.textContent).toContain("will be created on save");
    expect(t.btn("Save").disabled).toBe(false);
    writes = [fx("write-create")];
    t.btn("Save").click();
    await settle();
    expect(writeCalls()[0].expect).toBe("none");
    expect(t.root.textContent).not.toContain("will be created on save");
    t.dispose();
  });

  test("disconnected: Save is disabled with a reason, and back when reconnected (which re-reads)", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    t.sock.drop();
    await settle();
    expect(t.btn("Save").disabled).toBe(true);
    expect(t.root.querySelector(".save-reason")!.textContent).toContain("Not connected");
    const before = readCalls();
    t.sock.open();
    await settle();
    expect(t.btn("Save").disabled).toBe(false);
    expect(readCalls()).toBeGreaterThan(before);
    t.dispose();
  });

  test("invalidate: same sha does nothing; a new sha reloads quietly when clean", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    t.sock.send({ type: "invalidate", keys: "all" });
    await settle();
    expect(ed.setDocs).toEqual([]);
    const next = fx("read");
    next.data = { ...next.data, content: "changed\n", sha: "e".repeat(64) };
    reads = [next];
    t.sock.send({ type: "invalidate", keys: "all" });
    await settle();
    expect(ed.setDocs).toEqual(["changed\n"]);
    expect(t.root.querySelector(".edit-banner")).toBeNull();
    t.dispose();
  });

  test("invalidate while dirty: banner; text stays; keep mine sends expect with the disk sha", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    ed.type("mine\n");
    const next = fx("read");
    next.data = { ...next.data, content: "theirs\n", sha: "e".repeat(64) };
    reads = [next];
    t.sock.send({ type: "invalidate", keys: "all" });
    await settle();
    expect(t.root.querySelector(".edit-banner")!.textContent).toContain("Your text is kept");
    expect(ed.setDocs).toEqual([]);
    writes = [fx("write-success")];
    t.btn("Keep mine").click();
    await settle();
    expect(writeCalls()).toEqual([{ target: "ghostty", content: "mine\n", expect: "e".repeat(64) }]);
    expect(t.root.querySelector(".edit-banner")).toBeNull();
    t.dispose();
  });

  test("banner: reload takes the disk text; diff opens the merge view with both texts", async () => {
    const ed = fakeEditor();
    const diff = fakeDiff();
    const t = await mount("/edit/ghostty", { editor: ed, diff });
    ed.type("mine\n");
    const next = fx("read");
    next.data = { ...next.data, content: "theirs\n", sha: "e".repeat(64) };
    reads = [next];
    t.sock.send({ type: "invalidate", keys: "all" });
    await settle();
    t.btn("Show diff").click();
    await settle();
    expect(diff.calls).toEqual([["mine\n", "theirs\n"]]);
    t.btn("Reload").click();
    await settle();
    expect(ed.setDocs).toEqual(["theirs\n"]);
    expect(t.root.querySelector(".edit-banner")).toBeNull();
    expect(diff.destroyed).toBe(1);
    expect(t.root.textContent).not.toContain("Unsaved changes");
    t.dispose();
  });

  test("save conflict: nothing lost; the banner offers the same choices", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    ed.type("mine\n");
    writes = [fx("write-conflict")];
    const cur = fx("read");
    cur.data = { ...cur.data, content: "theirs\n", sha: fx("write-conflict").data.current_sha };
    reads = [cur];
    t.btn("Save").click();
    await settle();
    expect(t.root.querySelector(".edit-banner")!.textContent).toContain("Not saved");
    expect(ed.doc).toBe("mine\n");
    expect(t.btn("Reload")).toBeTruthy();
    expect(t.btn("Show diff")).toBeTruthy();
    writes = [fx("write-success")];
    t.btn("Keep mine").click();
    await settle();
    expect(writeCalls().at(-1)!.expect).toBe(fx("write-conflict").data.current_sha);
    t.dispose();
  });

  test("text typed during an in-flight save stays dirty", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    ed.type("first\n");
    let release!: (v: unknown) => void;
    writes = [new Promise((r) => (release = r))];
    t.btn("Save").click();
    await settle();
    expect(t.btn("Save").disabled).toBe(true);
    ed.type("first, second\n");
    release(fx("write-success"));
    await settle();
    expect(t.root.textContent).toContain("Unsaved changes");
    t.dispose();
  });

  test("read-only: editor read-only, Save disabled, override address from the hint is offered", async () => {
    const rep = fx("read-followed");
    rep.warnings = [{ code: "edit-followed-item", message: "m", hint: "Run `dots edit pkg:shell` instead.", provenance: [] }];
    reads = [rep];
    const ed = fakeEditor();
    const t = await mount("/edit/shell", { editor: ed });
    expect(ed.readOnly).toBe(true);
    expect(t.btn("Save").disabled).toBe(true);
    expect(t.root.textContent).toContain("pkg:shell");
    t.btn("Edit the override").click();
    await settle();
    expect(t.history.get()).toBe("/edit/pkg:shell");
    t.dispose();
  });

  test("a broken repo: warnings above the editor; edit-repo-broken shown as its sentence", async () => {
    reads = [fx("read-repo-broken")];
    const a = await mount("/edit/ghostty", { editor: fakeEditor() });
    expect(a.root.textContent).toContain("is not valid TOML");
    expect(a.root.querySelector(".editor-host")).toBeTruthy();
    expect(a.root.textContent).not.toContain("The repo could not be loaded");
    a.dispose();
    reads = [fx("read-override-repo-broken")];
    const b = await mount("/edit/pkg:ghostty", { editor: fakeEditor() });
    expect(b.root.textContent).toContain("the repo does not load, so `pkg:ghostty` cannot be resolved");
    expect(b.root.textContent).toContain("edit-repo-broken");
    b.dispose();
  });
});

describe("unsaved guard", () => {
  test("navigating away while dirty asks; Stay keeps the text, Leave goes", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    ed.type("mine\n");
    t.root.querySelector<HTMLAnchorElement>('nav a[href="/packages"]')!.click();
    await settle();
    expect(t.root.querySelector('[role="alertdialog"]')).toBeTruthy();
    expect(document.activeElement!.textContent).toBe("Stay");
    t.btn("Stay").click();
    await settle();
    expect(t.history.get()).toBe("/edit/ghostty");
    expect(t.root.querySelector('[role="alertdialog"]')).toBeNull();
    t.root.querySelector<HTMLAnchorElement>('nav a[href="/packages"]')!.click();
    await settle();
    t.btn("Leave").click();
    await settle();
    expect(t.history.get()).toBe("/packages");
    t.dispose();
  });

  test("clean: no question. beforeunload only while dirty", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    const unload = () => {
      const e = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(e);
      return e.defaultPrevented;
    };
    expect(unload()).toBe(false);
    ed.type("mine\n");
    await settle();
    expect(unload()).toBe(true);
    ed.type(fx("read").data.content);
    await settle();
    expect(unload()).toBe(false);
    t.root.querySelector<HTMLAnchorElement>('nav a[href="/packages"]')!.click();
    await settle();
    expect(t.history.get()).toBe("/packages");
    t.dispose();
  });

  test("openEditor(other, here) while dirty asks first; leaving loads the other target", async () => {
    const ed = fakeEditor();
    const t = await mount("/edit/ghostty", { editor: ed });
    ed.type("mine\n");
    await t.client.openEditor("other", "here");
    await settle();
    expect(t.root.querySelector('[role="alertdialog"]')).toBeTruthy();
    expect(t.history.get()).toBe("/edit/ghostty");
    t.btn("Leave").click();
    await settle();
    expect(t.history.get()).toBe("/edit/other");
    expect(reqs.filter((r) => r.url === "/api/edit/read").at(-1)!.body.target).toBe("other");
    t.dispose();
  });
});

describe("openEditor and EditButton", () => {
  test("here navigates; external posts and says so; errors show the server's message; no stub message", async () => {
    const t = await mount("/");
    await t.client.openEditor("ghostty:config/macos", "here");
    await settle();
    expect(t.history.get()).toBe("/edit/ghostty:config/macos");
    await t.client.openEditor("ghostty", "external");
    expect(reqs.find((r) => r.url === "/api/edit/open")!.body).toEqual({ target: "ghostty" });
    expect(t.client.notice()).toBe("Opened /p/package.toml in the editor");
    openReply = { status: 502, body: { code: "editor-failed", message: "The editor `code` could not be started" } };
    await t.client.openEditor("ghostty", "external");
    expect(t.client.notice()).toBe("The editor `code` could not be started");
    openReply = { status: 409, body: { code: "edit-followed-item", message: "followed", } };
    await t.client.openEditor("shell", "external");
    expect(t.client.notice()).not.toContain("not available yet");
    openReply = { status: 200, body: { path: "/p/package.toml", created: false } };
    t.client.dismissNotice();
    t.dispose();
  });

  test("EditButton: the main button follows the setting; the menu overrides it; Escape closes", async () => {
    const { EditButton } = await import("../app/ui/EditButton.tsx");
    const { render } = await import("solid-js/web");
    const { client } = await import("../app/lib/api.ts");
    const history: string[] = [];
    client.setNavigate((to) => history.push(to));
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(() => <EditButton target="ghostty" />, root);
    await settle();
    const main = root.querySelector<HTMLButtonElement>(".edit-main")!;
    expect(main.textContent).toBe("Edit");
    main.click();
    await settle();
    expect(history).toEqual(["/edit/ghostty"]);
    const toggle = root.querySelector<HTMLButtonElement>(".edit-toggle")!;
    expect(toggle.getAttribute("aria-haspopup")).toBe("menu");
    toggle.click();
    await settle();
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    press(root.querySelector(".edit-menu")!, { key: "Escape" });
    await settle();
    expect(root.querySelector(".edit-menu")).toBeNull();
    toggle.click();
    await settle();
    [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Open in editor")!.click();
    await settle();
    expect(reqs.some((r) => r.url === "/api/edit/open" && r.body.target === "ghostty")).toBe(true);
    dispose();
    client.setNavigate(undefined);
  });

  test("without a mode the server default decides (fetched once); EditButton follows it, the menu overrides it", async () => {
    health = { version: "x", dots: "d", editDefault: "external" };
    const { createClient } = await import("../app/lib/api.ts");
    const { EditButton } = await import("../app/ui/EditButton.tsx");
    const { render } = await import("solid-js/web");
    const c = createClient({ token: () => "tok" });
    const nav: string[] = [];
    c.setNavigate((to) => nav.push(to));
    await c.openEditor("ghostty");
    await c.openEditor("ghostty");
    expect(reqs.filter((r) => r.url === "/api/health").length).toBe(1);
    expect(reqs.filter((r) => r.url === "/api/edit/open").length).toBe(2);
    const root = document.createElement("div");
    document.body.append(root);
    const dispose = render(() => <EditButton target="ghostty" client={c} />, root);
    await settle();
    expect(root.querySelector(".edit-main")!.textContent).toBe("Open in editor");
    root.querySelector<HTMLButtonElement>(".edit-toggle")!.click();
    await settle();
    [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Edit here")!.click();
    await settle();
    expect(nav).toEqual(["/edit/ghostty"]);
    dispose();
  });

  test("a failing health answer falls back to here", async () => {
    const { createClient } = await import("../app/lib/api.ts");
    const c = createClient({ token: () => "tok", fetch: async () => { throw new Error("down"); } });
    const nav: string[] = [];
    c.setNavigate((to) => nav.push(to));
    await c.openEditor("ghostty");
    expect(nav).toEqual(["/edit/ghostty"]);
  });

});

describe("real CodeMirror", () => {
  test("the route mounts the editor with the file, and the nonce style is not inline in our DOM", async () => {
    const meta = document.createElement("meta");
    meta.name = "csp-nonce";
    meta.content = "abc123";
    document.head.append(meta);
    const t = await mount("/edit/ghostty", { real: true });
    for (let i = 0; i < 20 && !t.root.querySelector(".cm-content"); i++) await new Promise((r) => setTimeout(r, 25));
    const cm = t.root.querySelector(".cm-content");
    expect(cm).toBeTruthy();
    expect(cm!.textContent).toContain('name = "ghostty"');
    expect(t.root.querySelector("main")!.textContent).not.toContain("The repo could not be loaded");
    expect([...t.root.querySelectorAll("[style]")].filter((e) => !e.closest(".cm-editor"))).toEqual([]);
    const styles = [...document.querySelectorAll("style")].filter((e) => e.textContent!.includes(".cm-"));
    expect(styles.length > 0 ? styles.every((e) => e.getAttribute("nonce") === "abc123") : true).toBe(true);
    t.dispose();
    meta.remove();
  });
});
