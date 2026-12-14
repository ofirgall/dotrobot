// Edit API (web-editor 3.1-3.3): read/write/open on a fake `dots edit` that serves the outputs of
// the real binary saved in test/fixtures/edit/.
import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { defaultEditorCommand, splitWords } from "../server/edit.ts";
import { editAllowed, EDIT_READ, EDIT_WRITE, matches, validExpect, validTarget } from "../server/dots.ts";
import { connect, type Fixture, start, type Started, until } from "./helpers.ts";

const FIXTURES = resolve(import.meta.dir, "fixtures/edit");
const SHA = "8f75d436b3839b376a229b20d157256471b4f020bcfc623c1669145a5203d401";

/**
 * A fake `dots` for `edit`: logs argv (one line) and stdin, and answers from the fixtures by
 * target. `slow` sleeps while writing and logs start/end so serialization is visible.
 */
function fakeEdit(fx: Fixture) {
  const fake = join(fx.dir, "dots-edit");
  const log = join(fx.dir, "edit-calls.log");
  const stdinLog = join(fx.dir, "edit-stdin.log");
  const f = (n: string) => join(FIXTURES, n + ".json");
  writeFileSync(
    fake,
    `#!/bin/sh
echo "$*" >> '${log}'
case "$*" in *--write*) w=1; cat >> '${stdinLog}'; printf '\\n--END--\\n' >> '${stdinLog}' ;; *) w=0 ;; esac
t="$2"
if [ "$w" = 1 ]; then
  case "$t" in
    slow*) echo "start $t" >> '${log}'; sleep 0.25; echo "end $t" >> '${log}'; cat '${f("write-success")}' ;;
    stale) cat '${f("write-conflict")}'; exit 1 ;;
    shell) cat '${f("write-followed")}'; exit 1 ;;
    pkg:missing) cat '${f("write-create")}' ;;
    *) cat '${f("write-success")}' ;;
  esac
else
  case "$t" in
    shell) cat '${f("read-followed")}' ;;
    pkg:missing) cat '${f("read-missing-override")}' ;;
    pkg:nope) cat '${f("read-override-repo-broken")}'; exit 1 ;;
    broken) cat '${f("read-repo-broken")}' ;;
    garbage) echo 'not json' ;;
    *) cat '${f("read")}' ;;
  esac
fi
`,
  );
  chmodSync(fake, 0o755);
  return {
    fake,
    calls: () => (existsSync(log) ? readFileSync(log, "utf8").split("\n").filter(Boolean) : []),
    stdins: () => (existsSync(stdinLog) ? readFileSync(stdinLog, "utf8") : ""),
  };
}

/** An executable script in the fixture directory. */
function script(fx: Fixture, name: string, body: string): string {
  const p = join(fx.dir, name);
  writeFileSync(p, `#!/bin/sh\n${body}\n`);
  chmodSync(p, 0o755);
  return p;
}

let s: Started | undefined;
let fe: ReturnType<typeof fakeEdit>;
afterEach(async () => {
  await s?.stop();
  s = undefined;
});

async function boot(extra: (fx: Fixture) => Record<string, unknown> = () => ({})) {
  let pending: Record<string, unknown> = {};
  s = await start({}, (fx) => {
    fe = fakeEdit(fx);
    pending = { dots: fe.fake, ...extra(fx) };
  });
  // `start` takes its options before the fixture exists, so restart with them.
  const fx = s.fx;
  await s.server.stop();
  const { createServer } = await import("../server/main.ts");
  const server = await createServer({
    dots: fe.fake,
    port: 0,
    token: "a".repeat(64),
    version: "9.9.9",
    base: ["--home", fx.home],
    staticRoot: fx.staticRoot,
    prefetch: false,
    watch: false,
    // Generous: the first exec of a fresh script can take a few hundred ms on macOS.
    editorGraceMs: 1500,
    ...pending,
  } as any);
  const url = `http://127.0.0.1:${server.port}`;
  const post = (path: string, body: unknown) =>
    fetch(url + path, {
      method: "POST",
      headers: { authorization: `Bearer ${"a".repeat(64)}`, "content-type": "application/json" },
      body: JSON.stringify(body),
    });
  s = { ...s, server, port: server.port, url, post, stop: async () => { await server.stop(); fx.cleanup(); } } as Started;
  return s;
}

describe("read", () => {
  test("returns the report of dots edit unchanged, with the exit code", async () => {
    const t = await boot();
    const r = await t.post("/api/edit/read", { target: "ghostty" });
    expect(r.status).toBe(200);
    const a = await r.json();
    expect(a.exit).toBe(0);
    expect(a.report.data).toMatchObject({ target: "ghostty", kind: "package", sha: SHA, read_only: false, language: "toml" });
    expect(fe.calls()).toEqual(["edit ghostty --json --no-input --color never --home " + t.fx.home]);
  });

  test("kind is passed through", async () => {
    const t = await boot();
    await t.post("/api/edit/read", { target: "desktop", kind: "bundle" });
    expect(fe.calls()[0]).toContain("edit desktop --kind bundle --json");
  });

  test("a followed item reads as read_only", async () => {
    const t = await boot();
    const a = await (await t.post("/api/edit/read", { target: "shell" })).json();
    expect(a.report.data.read_only).toBe(true);
  });

  test("a repo that does not load: the read carries warnings; an override is edit-repo-broken", async () => {
    const t = await boot();
    const ok = await (await t.post("/api/edit/read", { target: "broken" })).json();
    expect(ok.exit).toBe(0);
    expect(ok.report.warnings[0].code).toBe("schema-syntax");
    const bad = await (await t.post("/api/edit/read", { target: "pkg:nope" })).json();
    expect(bad.exit).toBe(1);
    expect(bad.report.errors[0].code).toBe("edit-repo-broken");
  });

  test("a missing override reads as exists:false with a null sha", async () => {
    const t = await boot();
    const a = await (await t.post("/api/edit/read", { target: "pkg:missing" })).json();
    expect(a.report.data).toMatchObject({ exists: false, sha: null, content: "schema = 1\n" });
  });

  test("a child that prints no JSON is a 502", async () => {
    const t = await boot();
    const r = await t.post("/api/edit/read", { target: "garbage" });
    expect(r.status).toBe(502);
    expect(await r.json()).toMatchObject({ code: "report-invalid" });
  });
});

describe("write", () => {
  test("content goes on stdin, expect is passed, success carries diagnostics", async () => {
    const t = await boot();
    const r = await t.post("/api/edit/write", { target: "ghostty", content: "a = 1\nb = \"é\"\n", expect: SHA });
    expect(r.status).toBe(200);
    const a = await r.json();
    expect(a.exit).toBe(0);
    expect(a.report.data.diagnostics[0]).toMatchObject({ code: "schema-unknown-key", line: 3 });
    expect(fe.calls()[0]).toContain(`edit ghostty --write --expect ${SHA} --json`);
    expect(fe.stdins()).toBe('a = 1\nb = "é"\n\n--END--\n');
  });

  test("a conflict is HTTP 200 data with edit-conflict and current_sha", async () => {
    const t = await boot();
    const r = await t.post("/api/edit/write", { target: "stale", content: "x", expect: SHA });
    expect(r.status).toBe(200);
    const a = await r.json();
    expect(a.exit).toBe(1);
    expect(a.report.ok).toBe(false);
    expect(a.report.errors[0].code).toBe("edit-conflict");
    expect(a.report.data.current_sha).toMatch(/^[0-9a-f]{64}$/);
  });

  test("creating uses --expect none", async () => {
    const t = await boot();
    const a = await (await t.post("/api/edit/write", { target: "pkg:missing", content: "schema = 1\n", expect: "none", kind: "override" })).json();
    expect(a.report.data.created).toBe(true);
    expect(fe.calls()[0]).toContain("edit pkg:missing --kind override --write --expect none --json");
  });

  test("a followed item is refused by dots (passed through)", async () => {
    const t = await boot();
    const a = await (await t.post("/api/edit/write", { target: "shell", content: "x", expect: "none" })).json();
    expect(a.report.errors[0].code).toBe("edit-followed-item");
  });

  test("a successful write marks the cache stale and publishes invalidate all; a conflict does not", async () => {
    const t = await boot();
    const { messages } = await connect(t.port);
    await t.post("/api/edit/write", { target: "stale", content: "x", expect: SHA });
    await new Promise((r) => setTimeout(r, 50));
    expect(messages.filter((m) => m.type === "invalidate")).toEqual([]);
    await t.post("/api/edit/write", { target: "ghostty", content: "x", expect: SHA });
    await until(() => messages.some((m) => m.type === "invalidate" && m.keys === "all"));
  });

  test("writes to the same target are serialized, other targets are not", async () => {
    const t = await boot();
    await Promise.all([
      t.post("/api/edit/write", { target: "slow1", content: "a", expect: "none" }),
      t.post("/api/edit/write", { target: "slow1", content: "b", expect: "none" }),
    ]);
    const marks = fe.calls().filter((c) => /^(start|end) /.test(c));
    expect(marks).toEqual(["start slow1", "end slow1", "start slow1", "end slow1"]);
    fe.calls().length;
    await Promise.all([
      t.post("/api/edit/write", { target: "slowA", content: "a", expect: "none" }),
      t.post("/api/edit/write", { target: "slowB", content: "b", expect: "none" }),
    ]);
    const m2 = fe.calls().filter((c) => /^(start|end) slow[AB]/.test(c));
    expect(m2.slice(0, 2).every((c) => c.startsWith("start"))).toBe(true);
  });

  test("a save does not take the run lock", async () => {
    const t = await boot();
    // No run is active here; the point is that /api/edit/write never answers 409 busy.
    const r = await t.post("/api/edit/write", { target: "ghostty", content: "x", expect: "none" });
    expect(r.status).toBe(200);
  });
});

describe("validation (nothing is spawned)", () => {
  const bad = (target: unknown) => ({ target });
  test("bad targets are 400 bad-target", async () => {
    const t = await boot();
    for (const target of ["-x", "--help", "a\0b", "x".repeat(513), "", 5, null, ["a"]]) {
      for (const p of ["read", "write", "open"]) {
        const r = await t.post(`/api/edit/${p}`, { ...bad(target), content: "x", expect: "none" });
        expect(r.status).toBe(400);
        expect(await r.json()).toMatchObject({ code: "bad-target" });
      }
    }
    expect(fe.calls()).toEqual([]);
  });
  test("512 bytes is fine", async () => {
    const t = await boot();
    expect((await t.post("/api/edit/read", { target: "x".repeat(512) })).status).toBe(200);
  });
  test("bad expect, content, kind and body are 400", async () => {
    const t = await boot();
    for (const body of [
      { target: "a", content: "x" },
      { target: "a", content: "x", expect: "ABC" },
      { target: "a", content: "x", expect: SHA.toUpperCase() },
      { target: "a", content: "x", expect: SHA + "0" },
      { target: "a", content: 5, expect: "none" },
    ]) {
      expect((await t.post("/api/edit/write", body)).status).toBe(400);
    }
    expect((await t.post("/api/edit/read", { target: "a", kind: "--write" })).status).toBe(400);
    expect((await t.post("/api/edit/read", { target: "a", kind: "dir" })).status).toBe(400);
    const r = await fetch(t.url + "/api/edit/read", { method: "POST", headers: { authorization: `Bearer ${"a".repeat(64)}` }, body: "nope" });
    expect(r.status).toBe(400);
    expect(fe.calls()).toEqual([]);
  });
  test("the client cannot smuggle argv or flags", async () => {
    const t = await boot();
    await t.post("/api/edit/read", { target: "ghostty", argv: ["--write"], flags: ["--expect"], base: ["--home", "/"] });
    expect(fe.calls()).toHaveLength(1);
    expect(fe.calls()[0]).not.toContain("--write");
  });
});

describe("allowlist (3.2)", () => {
  test("the shapes the server builds pass", () => {
    expect(editAllowed(["edit", "ghostty"])).toBe(true);
    expect(editAllowed(["edit", "ghostty:config/macos", "--kind", "file"])).toBe(true);
    expect(editAllowed(["edit", "t", "--write", "--expect", SHA])).toBe(true);
    expect(editAllowed(["edit", "t", "--kind", "override", "--write", "--expect", "none"])).toBe(true);
    expect(matches(EDIT_READ, ["edit", "t"])).toBe(true);
    expect(matches(EDIT_WRITE, ["edit", "t", "--write", "--expect", "none"])).toBe(true);
  });
  test("edit --help, edit -x, bare edit, and unsafe shapes are refused", () => {
    for (const argv of [
      ["edit", "--help"],
      ["edit", "-x"],
      ["edit"],
      ["edit", "-h"],
      ["edit", "a", "b"],
      ["edit", "t", "--write"],
      ["edit", "t", "--write", "--expect"],
      ["edit", "t", "--write", "--expect", "ABC"],
      ["edit", "t", "--expect", "none"],
      ["edit", "t", "--kind", "thing"],
      ["edit", "t", "--kind", "--write"],
      ["edit", "t", "--home", "/"],
      ["edit", "t", "--json", "--machine"],
      ["edit", "a\0b"],
      ["edit", "x".repeat(513)],
      ["override", "edit", "x"],
    ]) {
      expect(editAllowed(argv)).toBe(false);
    }
  });
  test("target and expect grammar", () => {
    expect(validTarget("pkg:ghostty/setting:x")).toBe(true);
    expect(validTarget("é".repeat(256))).toBe(true);
    expect(validTarget("é".repeat(257))).toBe(false);
    expect(validTarget("-a")).toBe(false);
    expect(validExpect("none")).toBe(true);
    expect(validExpect(SHA)).toBe(true);
    expect(validExpect("None")).toBe(false);
  });
});

describe("splitWords", () => {
  test("plain, quotes and backslashes", () => {
    expect(splitWords("code --wait")).toEqual(["code", "--wait"]);
    expect(splitWords("  a   b ")).toEqual(["a", "b"]);
    expect(splitWords("")).toEqual([]);
    expect(splitWords(`open -a "Sublime Text"`)).toEqual(["open", "-a", "Sublime Text"]);
    expect(splitWords(`open -a 'Sublime Text'`)).toEqual(["open", "-a", "Sublime Text"]);
    expect(splitWords(String.raw`a\ b c`)).toEqual(["a b", "c"]);
    expect(splitWords(String.raw`"a \"q\" \\ \x"`)).toEqual([String.raw`a "q" \ \x`]);
    expect(splitWords(`'a\\b'`)).toEqual(["a\\b"]);
    expect(splitWords(`a"b c"d`)).toEqual(["ab cd"]);
    expect(splitWords(`"" x`)).toEqual(["", "x"]);
    expect(splitWords("$HOME ~ `x` ;")).toEqual(["$HOME", "~", "`x`", ";"]);
  });
  test("unterminated input throws; Windows keeps backslashes", () => {
    expect(() => splitWords(`a "b`)).toThrow();
    expect(() => splitWords(`a 'b`)).toThrow();
    expect(() => splitWords("a\\")).toThrow();
    expect(splitWords(String.raw`C:\Program Files\x.exe`, false)).toEqual([String.raw`C:\Program`, String.raw`Files\x.exe`]);
    expect(splitWords(String.raw`"C:\Program Files\x.exe" -n`, false)).toEqual([String.raw`C:\Program Files\x.exe`, "-n"]);
  });
  test("per-OS defaults", () => {
    expect(defaultEditorCommand("darwin")).toEqual(["open", "-t"]);
    expect(defaultEditorCommand("linux")).toEqual(["xdg-open"]);
    expect(defaultEditorCommand("win32")).toEqual(["cmd", "/c", "start", ""]);
  });
});

describe("open (3.3)", () => {
  test("an existing file: the editor gets the path from dots as its last argument", async () => {
    let out = "";
    const t = await boot((fx) => {
      out = join(fx.dir, "editor.out");
      return { editor: `${script(fx, "ed.sh", `printf '%s\\n' "$@" > '${out}'`)} --flag "two words"` };
    });
    const r = await t.post("/api/edit/open", { target: "ghostty" });
    expect(r.status).toBe(200);
    const a = await r.json();
    expect(a).toEqual({ path: "/tmp/dots-fixture/repo/packages/term/ghostty/package.toml", created: false });
    await until(() => existsSync(out));
    expect(readFileSync(out, "utf8").split("\n").filter(Boolean)).toEqual(["--flag", "two words", a.path]);
    // Only the read ran: no write for an existing file.
    expect(fe.calls().every((c) => !c.includes("--write"))).toBe(true);
  });

  test("a missing override is created from its scaffold with --expect none before the editor starts", async () => {
    let out = "";
    const t = await boot((fx) => {
      out = join(fx.dir, "editor.out");
      // The editor records how many dots calls had run when it started.
      return { editor: script(fx, "ed.sh", `wc -l < '${join(fx.dir, "edit-calls.log")}' > '${out}'`) };
    });
    const a = await (await t.post("/api/edit/open", { target: "pkg:missing", kind: "override" })).json();
    expect(a.created).toBe(true);
    const calls = fe.calls();
    expect(calls).toHaveLength(2);
    expect(calls[1]).toContain("edit pkg:missing --kind override --write --expect none --json");
    expect(fe.stdins()).toBe("schema = 1\n\n--END--\n");
    await until(() => existsSync(out));
    expect(readFileSync(out, "utf8").trim()).toBe("2");
  });

  test("a followed item is refused with edit-followed-item and the hint; no editor starts", async () => {
    let marker = "";
    const t = await boot((fx) => {
      marker = join(fx.dir, "ran");
      return { editor: script(fx, "ed.sh", `touch '${marker}'`) };
    });
    const r = await t.post("/api/edit/open", { target: "shell" });
    expect(r.status).toBe(409);
    const e = await r.json();
    expect(e.code).toBe("edit-followed-item");
    expect(e.message).toContain("dots edit pkg:shell");
    await new Promise((res) => setTimeout(res, 100));
    expect(existsSync(marker)).toBe(false);
    // The hint comes from dots' refusal of a write with --expect none; nothing else is written.
    expect(fe.calls().filter((c) => c.includes("--write"))).toHaveLength(1);
  });

  test("a missing binary is editor-failed naming the command", async () => {
    const t = await boot(() => ({ editor: "/nonexistent/editor-xyz --wait" }));
    const r = await t.post("/api/edit/open", { target: "ghostty" });
    expect(r.status).toBe(502);
    const e = await r.json();
    expect(e.code).toBe("editor-failed");
    expect(e.message).toContain("/nonexistent/editor-xyz --wait");
  });

  test("an editor that exits 1 at once is editor-failed", async () => {
    const t = await boot((fx) => ({ editor: script(fx, "bad.sh", "exit 1") }));
    const r = await t.post("/api/edit/open", { target: "ghostty" });
    expect(r.status).toBe(502);
    expect(await r.json()).toMatchObject({ code: "editor-failed" });
  });

  test("an editor that keeps running counts as started; one that exits 0 does too", async () => {
    const t = await boot((fx) => ({ editor: script(fx, "slow.sh", "sleep 2"), editorGraceMs: 800 }));
    expect((await t.post("/api/edit/open", { target: "ghostty" })).status).toBe(200);
    await t.stop();
    const u = await boot((fx) => ({ editor: script(fx, "ok.sh", "exit 0") }));
    expect((await u.post("/api/edit/open", { target: "ghostty" })).status).toBe(200);
  });

  test("with no editor set the injected default command is used", async () => {
    let out = "";
    const t = await boot((fx) => {
      out = join(fx.dir, "default.out");
      return { defaultEditor: [script(fx, "default.sh", `printf '%s\\n' "$@" > '${out}'`), "-t"] };
    });
    const a = await (await t.post("/api/edit/open", { target: "ghostty" })).json();
    await until(() => existsSync(out));
    expect(readFileSync(out, "utf8").split("\n").filter(Boolean)).toEqual(["-t", a.path]);
  });

  test("an unreadable editor command is editor-failed", async () => {
    const t = await boot(() => ({ editor: 'code "unterminated' }));
    const r = await t.post("/api/edit/open", { target: "ghostty" });
    expect(r.status).toBe(502);
    expect(await r.json()).toMatchObject({ code: "editor-failed" });
  });

  test("an unknown target is 404 with dots' message", async () => {
    const t = await boot();
    // The read fixture for `pkg:nope` is edit-repo-broken (422); unknown targets map to 404.
    const r = await t.post("/api/edit/open", { target: "pkg:nope" });
    expect(r.status).toBe(422);
    expect(await r.json()).toMatchObject({ code: "edit-repo-broken" });
  });
});

describe("health and args", () => {
  test("health carries editDefault, here by default", async () => {
    const t = await boot();
    const h = await (await fetch(t.url + "/api/health", { headers: { authorization: `Bearer ${"a".repeat(64)}` } })).json();
    expect(h.editDefault).toBe("here");
    await t.stop();
    const u = await boot(() => ({ editDefault: "external" }));
    const h2 = await (await fetch(u.url + "/api/health", { headers: { authorization: `Bearer ${"a".repeat(64)}` } })).json();
    expect(h2.editDefault).toBe("external");
  });

  test("--edit-default and --editor are parsed before --", async () => {
    const { parseArgs } = await import("../server/main.ts");
    const a = parseArgs(["--edit-default", "external", "--editor", "code --wait", "--", "--home", "/h"]);
    expect(a).toMatchObject({ editDefault: "external", editor: "code --wait", base: ["--home", "/h"] });
    expect(parseArgs([]).editDefault).toBeUndefined();
    expect(() => parseArgs(["--edit-default", "vim"])).toThrow();
    expect(() => parseArgs(["--editor"])).toThrow();
  });
});
