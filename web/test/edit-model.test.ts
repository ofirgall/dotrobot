import { describe, expect, test } from "bun:test";
import * as m from "../app/edit/model.ts";

const A = { sha: "a".repeat(64), content: "one\n" };
const B = { sha: "b".repeat(64), content: "two\n" };

describe("edit model (E4)", () => {
  test("same sha: nothing changes, dirty or not", () => {
    const s = m.edit(m.init(A), "mine\n");
    const r = m.applyDisk(s, A);
    expect(r.action).toBe("none");
    expect(r.state).toBe(s);
    expect(m.applyDisk(m.init(A), A).action).toBe("none");
  });

  test("different sha and clean: quiet reload", () => {
    const r = m.applyDisk(m.init(A), B);
    expect(r.action).toBe("replaced");
    expect(r.state.doc).toBe("two\n");
    expect(r.state.base).toEqual(B);
    expect(m.isDirty(r.state)).toBe(false);
  });

  test("different sha and dirty: banner, doc kept, disk remembered", () => {
    const s = m.edit(m.init(A), "mine\n");
    const r = m.applyDisk(s, B);
    expect(r.action).toBe("banner");
    expect(r.state.doc).toBe("mine\n");
    expect(r.state.disk).toEqual(B);
    expect(m.isDirty(r.state)).toBe(true);
    // The same disk version again does not change anything.
    expect(m.applyDisk(r.state, B).state).toBe(r.state);
  });

  test("reload takes the disk version; keep mine expects the disk sha", () => {
    const banner = m.applyDisk(m.edit(m.init(A), "mine\n"), B).state;
    expect(m.expectOf(banner)).toBe(B.sha!);
    const r = m.reload(banner);
    expect(r.doc).toBe("two\n");
    expect(r.base).toEqual(B);
    expect(r.disk).toBeUndefined();
    expect(m.expectOf(r)).toBe(B.sha!);
  });

  test("the expect is the base sha, or none for a new file", () => {
    expect(m.expectOf(m.init(A))).toBe(A.sha);
    expect(m.expectOf(m.init({ sha: null, content: "schema = 1\n" }))).toBe("none");
  });

  test("save success: base is what was sent; text typed during the save stays dirty", () => {
    let s = m.edit(m.init(A), "mine\n");
    const start = m.saveStart(s);
    expect(start.expect).toBe(A.sha!);
    s = m.edit(start.state, "mine, more\n");
    expect(m.applyDisk(s, B).action).toBe("deferred");
    s = m.saveDone(s, start.sent, "c".repeat(64));
    expect(s.base).toEqual({ sha: "c".repeat(64), content: "mine\n" });
    expect(s.saving).toBe(false);
    expect(m.isDirty(s)).toBe(true);
    expect(m.isDirty(m.saveDone(m.saveStart(m.edit(m.init(A), "x")).state, "x", "d".repeat(64)))).toBe(false);
  });

  test("save conflict enters the banner state; keep mine then uses the disk sha", () => {
    const s = m.saveConflict(m.saveStart(m.edit(m.init(A), "mine\n")).state, B);
    expect(s.disk).toEqual(B);
    expect(s.via).toBe("save");
    expect(s.saving).toBe(false);
    expect(m.saveStart(s).expect).toBe(B.sha!);
    expect(m.saveFailed(m.saveStart(m.init(A)).state).saving).toBe(false);
  });

  test("line and column map to offsets, clamped", () => {
    const t = "ab\ncde\n";
    expect(m.offsetOf(t, 1, 1)).toBe(0);
    expect(m.offsetOf(t, 2, 3)).toBe(5);
    expect(m.offsetOf(t, 2, 99)).toBe(6);
    expect(m.offsetOf(t, 99, 1)).toBe(t.length);
    expect(m.offsetOf(t)).toBe(0);
    expect(m.lineCol(t, 5)).toEqual({ line: 2, col: 3 });
  });
});
