import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { parseUnifiedDiff } from "../../app/panels/_activity/diff.tsx";

const DIFF = `--- a/f
+++ b/f
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
@@ -10,2 +10,3 @@ fn
 ten
+eleven
 twelve
`;

describe("parseUnifiedDiff", () => {
  test("numbers and kinds", () => {
    const l = parseUnifiedDiff(DIFF);
    expect(l.map((x) => x.kind)).toEqual([
      "meta", "meta", "hunk", "context", "del", "add", "context", "hunk", "context", "add", "context",
    ]);
    expect(l.slice(3, 7).map((x) => [x.oldNo, x.newNo])).toEqual([[1, 1], [2, null], [null, 2], [3, 3]]);
    expect(l.slice(8).map((x) => [x.oldNo, x.newNo, x.text])).toEqual([
      [10, 10, "ten"], [null, 11, "eleven"], [11, 12, "twelve"],
    ]);
  });
  test("a deleted line starting with dashes is not a file header", () => {
    const l = parseUnifiedDiff("@@ -1,2 +1,1 @@\n--- x\n keep\n");
    expect(l[1]).toMatchObject({ kind: "del", text: "-- x", oldNo: 1 });
  });
});

describe("<Diff>", () => {
  beforeAll(() => GlobalRegistrator.register());
  afterAll(() => GlobalRegistrator.unregister());
  test("renders symbols, numbers and classes as text", async () => {
    const { render } = await import("solid-js/web");
    const { Diff } = await import("../../app/panels/_activity/diff.tsx");
    const host = document.createElement("div");
    render(() => <Diff text={DIFF + "+<b>x</b>\n"} />, host);
    const rows = [...host.querySelectorAll("tr")];
    expect(rows.find((x) => x.className === "diff-add")!.querySelector(".diff-sym")!.textContent).toBe("+");
    expect(rows.find((x) => x.className === "diff-del")!.querySelector(".diff-sym")!.textContent).toBe("-");
    expect(host.querySelector("b")).toBeNull();
    expect(host.textContent).toContain("<b>x</b>");
  });
});
