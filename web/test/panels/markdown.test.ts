import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";

let renderMarkdown: (s: string) => string;
let Markdown: (p: { source: string }) => any;

beforeAll(async () => {
  GlobalRegistrator.register();
  ({ renderMarkdown, Markdown } = await import("../../app/panels/_activity/markdown.tsx"));
});
afterAll(() => GlobalRegistrator.unregister());

const BAD = [
  /<script/i, /onerror/i, /onload/i, /on\w+=/i, /javascript:/i, /data:/i, /<iframe/i, /<svg/i,
  /<object/i, /<embed/i, /<form/i, /<img/i, /<style/i, /style=/i, /vbscript:/i,
];
const clean = (html: string) => {
  for (const re of BAD) expect(html).not.toMatch(re);
};

const HOSTILE: Record<string, string> = {
  script: "<script>alert(1)</script>",
  img: "<img src=x onerror=alert(1)>",
  js: "[x](javascript:alert(1))",
  jsCase: "[x](JaVaScRiPt:alert(1))",
  jsEntity: "[x](java&#x09;script:alert(1))",
  jsTab: "[x](java\tscript:alert(1))",
  jsSpace: "[x]( javascript:alert(1))",
  data: "[x](data:text/html;base64,PHNjcmlwdD4=)",
  imgJs: "![a](javascript:alert(1))",
  svg: "<svg onload=alert(1)>",
  iframe: "<iframe src=//evil>",
  object: "<object data=x>",
  form: "<form action=x><button>",
  anchor: '<a href="javascript:alert(1)">x</a>',
  vb: "[x](vbscript:msgbox)",
  auto: "<javascript:alert(1)>",
  ref: "[x][r]\n\n[r]: javascript:alert(1)",
  table: "| a |\n|---|\n| <img src=x onerror=alert(1)> |",
  tableLink: "| a |\n|---|\n| <a href=javascript:alert(1)>y</a> |",
  style: "<style>*{}</style><p style='x:y'>t</p>",
};

describe("renderMarkdown hostile input", () => {
  for (const [name, src] of Object.entries(HOSTILE)) {
    test(name, () => {
      clean(renderMarkdown(src));
    });
  }
  test("javascript link keeps its text but loses href", () => {
    const html = renderMarkdown("[click](javascript:alert(1))");
    expect(html).toContain("click");
    expect(html).not.toContain("href");
  });
  test("relative and obfuscated links lose href", () => {
    for (const s of ["[x](/rel)", "[x](rel/path)", "[x](//evil.com)", "[x](JaVaScRiPt:alert(1))"]) {
      expect(renderMarkdown(s)).not.toContain("href");
    }
  });
  test("image renders as its alt text", () => {
    const html = renderMarkdown("![alt text](https://evil/track.png)");
    expect(html).toContain("alt text");
    expect(html).not.toContain("evil");
    expect(html).not.toContain("<img");
  });
  test("alt text is escaped", () => {
    const html = renderMarkdown("![<b>x</b>](https://e/a.png)");
    expect(html).not.toContain("<b>");
  });
});

describe("renderMarkdown ordinary markdown", () => {
  test("headings, lists, blockquote", () => {
    const html = renderMarkdown("# T\n\n- a\n- b\n\n1. c\n\n> q\n");
    expect(html).toContain("<h1>T</h1>");
    expect(html).toContain("<ul>");
    expect(html).toContain("<ol>");
    expect(html).toContain("<blockquote>");
  });
  test("fenced code is escaped", () => {
    const html = renderMarkdown("```\n<b>&x</b>\n```");
    expect(html).toContain("<pre><code>");
    expect(html).toContain("&lt;b&gt;&amp;x&lt;/b&gt;");
    expect(html).not.toContain("<b>");
  });
  test("https link opens safely", () => {
    const html = renderMarkdown("[x](https://example.com/a?b=1)");
    expect(html).toContain('href="https://example.com/a?b=1"');
    expect(html).toContain('target="_blank"');
    expect(html).toContain('rel="noopener noreferrer"');
  });
  test("mailto link kept", () => {
    expect(renderMarkdown("[m](mailto:a@b.co)")).toContain('href="mailto:a@b.co"');
  });
  test("table kept", () => {
    expect(renderMarkdown("| a |\n|---|\n| b |")).toContain("<table>");
  });
  test("raw html is dropped, its text kept", () => {
    const html = renderMarkdown("a <b>x</b> c");
    expect(html).not.toContain("<b>");
    expect(html).not.toContain("&lt;");
    expect(html).toContain("a x c");
  });
});

describe("<Markdown>", () => {
  test("mounted DOM has no script, img or on* attributes", async () => {
    const { render } = await import("solid-js/web");
    const host = document.createElement("div");
    const src = Object.values(HOSTILE).join("\n\n") + "\n\n[ok](https://example.com)";
    render(() => Markdown({ source: src }), host);
    expect(host.querySelector("script,img,iframe,svg,object,embed,form,style")).toBeNull();
    for (const el of host.querySelectorAll("*")) {
      for (const a of el.getAttributeNames()) {
        expect(["href", "target", "rel", "class"]).toContain(a);
        expect(a.startsWith("on")).toBe(false);
      }
      if (el.hasAttribute("href")) expect(el.getAttribute("href")).toMatch(/^(https?:|mailto:)/);
    }
    expect(host.querySelector("a[href]")!.getAttribute("rel")).toBe("noopener noreferrer");
  });
});
