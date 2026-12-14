import { describe, expect, test } from "bun:test";
import { buildHome } from "../app/panels/home/model.ts";
import type { Answer } from "../app/lib/api.ts";
import type { DoctorReport, LintReport, LogReport, SourcesReport, StatusReport } from "../app/lib/types.gen.ts";

const NOW = Date.UTC(2026, 11, 14, 12, 0, 0);
const MIN = 60_000;

const env = { warnings: [], errors: [] };
const ans = <R extends { ok: boolean }>(report: R, ageMs = 0, stale = false): Answer<any> => ({
  key: "k",
  report: report as any,
  fetchedAt: NOW - ageMs,
  stale,
  exit: report.ok ? 0 : 1,
});

const item = (name: string, state: string, area = "packages", extra = {}) => ({
  area, name, package: name, state, detail: "", have: null, want: null, latest: null, provider: "brew", hints: [], ...extra,
});

const status = (items: unknown[], counts: Record<string, Record<string, number>> = {}, attention = 0): Answer<StatusReport> =>
  // Like the CLI: `status` is not ok (exit 2) whenever something needs attention, data and all.
  ans({ schema: "dots/status@1", ok: attention === 0, ...env, data: { view: "all", attention, items, counts: { packages: {}, files: {}, ...counts } } });
const log = (entries: unknown[] = []): Answer<LogReport> =>
  ans({ schema: "dots/log@1", ok: true, ...env, data: { runs: [], entries, host: null, package: null, since: null } });
const doctor = (findings: unknown[] = []): Answer<DoctorReport> =>
  ans({ schema: "dots/doctor@1", ok: true, ...env, data: { checks: [{ id: "path-order", status: findings.length ? "error" : "ok", findings }], summary: { errors: findings.length, passed: 1, warnings: 0 } } });
const lint = (errors: unknown[] = []): Answer<LintReport> =>
  ans({ schema: "dots/lint@1", ok: errors.length === 0, warnings: [], errors, data: { bundles: 1, packages: 1, errors: errors.length, warnings: 0 } });
const sources = (list: unknown[]): Answer<SourcesReport> =>
  ans({ schema: "dots/sources@1", ok: true, ...env, data: { sources: list } });

const diag = (code: string, message: string, file: string, line: number) => ({
  code, message, hint: "Fix it.", provenance: [{ source: "x", file, line, col: 3 }],
});
const loadFailure = () =>
  ans({
    schema: "dots/status@1", ok: false, warnings: [], data: {},
    errors: [diag("schema-syntax", "packages/ripgrep/package.toml:2 is not valid TOML", "packages/ripgrep/package.toml", 2)],
  });

describe("Home model", () => {
  test("all good: the headline, the ok count, and no sections", () => {
    const m = buildHome({
      status: status([item("rg", "ok")], { packages: { ok: 12 }, files: { ok: 30 } }),
      lint: lint(), log: log(), doctor: doctor(), sources: sources([{ name: "s", behind: 0, changed: 0, pull_blockers: [] }]), now: NOW,
    });
    expect(m).toMatchObject({ kind: "ok", headline: "All good", count: 0, sections: [], okLine: "12 packages · 30 files ok" });
  });

  test("loading until the status report arrives", () => {
    expect(buildHome({ now: NOW })).toMatchObject({ kind: "loading", sections: [] });
  });

  test("mixed attention: the terminal's sections, in its order, each only when it has rows", () => {
    const entries = [
      { kind: "journal", run: "last", op: "install", pkg: "jq", provider: "brew", to: "1.7", exit: 1 },
      { kind: "journal", run: "last", op: "install", pkg: "fd", provider: "brew", to: "9", exit: 0 },
      { kind: "journal", run: "old", op: "install", pkg: "bat", provider: "brew", to: "1", exit: 1 },
    ];
    const m = buildHome({
      status: status(
        [
          item("ripgrep", "outdated", "packages", { detail: "14.0 -> 14.1" }),
          item("wget", "missing"),
          item("sleepy", "drift"),
          item("kv", "unmanaged"),
          item("sshd", "pending-restart", "services"),
          item("~/.gitconfig", "drift", "files"),
          item("~/.zshrc", "ok", "files"),
          item("t1", "pending", "todos", { detail: "Sign in to 1Password", package: "1password" }),
          item("t2", "done", "todos"),
        ],
        { packages: { ok: 1 } },
        5, // status's own count: outdated, missing, drift, restart, file drift
      ),
      lint: lint([diag("unknown-package", "unknown package `ripgerp`", "bundles/cli.toml", 2)]),
      log: log(entries),
      doctor: doctor([
        { severity: "error", subject: "providers", message: "brew is not on PATH", fix: "dots doctor --fix" },
        { severity: "warn", subject: "env", message: "just a warning", fix: "" },
      ]),
      sources: sources([
        { name: "team", behind: 3, changed: 2, pull_blockers: [{ code: "dirty", message: "x" }] },
        { name: "uptodate", behind: 0, changed: 0, pull_blockers: [] },
      ]),
      now: NOW,
    });
    expect(m.sections.map((s) => s.title)).toEqual(["Problems", "Needs attention", "Updates", "Todo", "Files", "Bundle updates"]);
    const rows = (id: string) => m.sections.find((s) => s.id === id)!.rows;
    expect(rows("problems").map((r) => [r.text, r.where])).toEqual([
      ["unknown package `ripgerp`", "bundles/cli.toml:2"], // lint
      ["jq", undefined], // the last run's failed step only, not the old run's
      ["providers", undefined], // doctor errors only, not warnings
    ]);
    expect(rows("problems")[1]).toMatchObject({ state: "failed", detail: "install 1.7 failed in the last run" });
    expect(rows("problems")[2]).toMatchObject({ detail: "brew is not on PATH", hint: "dots doctor --fix" });
    // packages first (most urgent first), then bins, settings and services
    expect(rows("attention").map((r) => [r.text, r.state])).toEqual([["wget", "missing"], ["sleepy", "drift"], ["sshd", "pending-restart"]]);
    expect(rows("updates").map((r) => r.text)).toEqual(["ripgrep"]);
    expect(rows("todo")).toMatchObject([{ text: "Sign in to 1Password", detail: "1password", state: "pending" }]);
    expect(rows("files").map((r) => r.text)).toEqual(["~/.gitconfig"]);
    expect(rows("sources")).toMatchObject([{ text: "team", state: "outdated", detail: "3 commits behind · 2 changed · pull would stop" }]);
    // the terminal's headline: status's attention plus the problems
    expect(m.count).toBe(5 + 3);
    expect(m.headline).toBe("8 things need attention");
    expect(m.kind).toBe("attention");
    expect(m.okLine).toBe("1 package ok");
  });

  test("one thing reads in the singular; sources are listed only once their data is ready", () => {
    const m = buildHome({ status: status([item("ripgrep", "outdated")], {}, 1), now: NOW });
    expect(m.headline).toBe("1 thing needs attention");
    expect(m.sections.map((s) => s.id)).toEqual(["updates"]);
  });

  test("a last run without failures adds no problem", () => {
    const m = buildHome({ status: status([]), log: log([{ kind: "journal", run: "r", op: "install", pkg: "x", exit: 0 }]), now: NOW });
    expect(m.kind).toBe("ok");
  });

  test("broken repo: the load error is a problem with file and line; lint is not asked of a broken repo", () => {
    const m = buildHome({
      status: loadFailure(),
      lint: lint([diag("unknown-package", "from lint", "bundles/cli.toml", 2)]),
      log: log(),
      now: NOW,
    });
    expect(m.kind).toBe("broken");
    expect(m.headline).toBe("The repo could not be loaded");
    expect(m.sections.map((s) => s.id)).toEqual(["problems"]);
    expect(m.sections[0]!.rows).toMatchObject([
      { where: "packages/ripgrep/package.toml:2", detail: "schema-syntax", hint: "Fix it." },
    ]);
    expect(m.okLine).toBeUndefined();
  });

  test("every section carries the age of its data; old or invalidated data is stale", () => {
    const m = buildHome({
      status: ans({ ...status([item("ripgrep", "outdated")]).report }, 3 * MIN),
      sources: ans({ ...sources([{ name: "team", behind: 1, changed: 0, pull_blockers: [] }]).report }, 30 * MIN),
      now: NOW,
    });
    const age = (id: string) => m.sections.find((s) => s.id === id)!.age;
    expect(age("updates")).toEqual({ text: "3 min ago", stale: false });
    expect(age("sources")).toEqual({ text: "30 min ago", stale: true }); // older than ten minutes
  });

  test("a section built from several reports shows the oldest one", () => {
    const m = buildHome({
      status: ans({ ...status([]).report }, 1 * MIN),
      doctor: ans({ ...doctor([{ severity: "error", subject: "p", message: "no providers", fix: "" }]).report }, 2 * 60 * MIN),
      lint: ans({ ...lint([diag("c", "m", "f", 1)]).report }, 5 * MIN, true),
      now: NOW,
    });
    expect(m.sections[0]!.age).toEqual({ text: "2 hours ago", stale: true });
  });

  test("a server-side stale flag styles the section stale even when recent", () => {
    const m = buildHome({ status: ans({ ...status([item("ripgrep", "outdated")]).report }, 0, true), now: NOW });
    expect(m.sections[0]!.age).toEqual({ text: "just now", stale: true });
  });
});
