// Untrusted markdown (todo bodies come from upstream repos) to sanitized HTML.
// Two layers: markdown-it with raw HTML off and images flattened to alt text, then a strict
// js-xss allowlist (string based, so it behaves the same in the browser and in tests).
// Output has no inline styles or handlers, so it is CSP-clean.
import MarkdownIt from "markdown-it";
import { escapeAttrValue, FilterXSS } from "xss";

// Raw HTML is parsed only so it can be discarded: both renderers below emit nothing, so it is
// neither interpreted nor echoed as text (an escaped `onerror=` would still be noise).
const md = new MarkdownIt({ html: true, linkify: false, typographer: false });
md.renderer.rules.html_block = () => "";
md.renderer.rules.html_inline = () => "";
// Let every link through markdown-it so unsafe ones reach the sanitizer, which drops the href
// and keeps the text; markdown-it would otherwise print `[x](javascript:...)` literally.
md.validateLink = () => true;
// Images never render as <img>: only their alt text, escaped.
md.renderer.rules.image = (tokens, idx) => md.utils.escapeHtml(tokens[idx]!.content);
// An autolink's text is its own URL; for an unsafe scheme show a placeholder instead.
md.core.ruler.push("unsafe_autolink", (state) => {
  for (const blk of state.tokens) {
    for (const [i, t] of (blk.children ?? []).entries()) {
      if (t.type !== "link_open" || t.markup !== "autolink") continue;
      const href = String(t.attrGet("href") ?? "");
      const text = blk.children![i + 1];
      if (!text) continue;
      if (!safeHref(href)) text.content = "[link removed]";
    }
  }
});

const TAGS = [
  "h1", "h2", "h3", "h4", "h5", "h6", "p", "ul", "ol", "li", "code", "pre", "blockquote",
  "em", "strong", "del", "s", "a", "hr", "br", "table", "thead", "tbody", "tr", "th", "td",
];
// Everything outside TAGS is dropped (script/style content included): svg, math, iframe,
// object, embed, form, input, style, script, img, base, meta, link.
const SAFE_SCHEMES = new Set(["http:", "https:", "mailto:"]);

function safeHref(href: string): boolean {
  // Unparsable (relative, unschemed) and leading-space or control-char hrefs are refused.
  if (href !== href.trim() || /[\u0000- \u007f]/.test(href)) return false;
  try {
    return SAFE_SCHEMES.has(new URL(href).protocol);
  } catch {
    return false;
  }
}

const whiteList: Record<string, string[]> = Object.fromEntries(TAGS.map((t) => [t, []]));
whiteList.a = ["href"];

const filter = new FilterXSS({
  whiteList,
  stripIgnoreTag: true,
  stripIgnoreTagBody: [
    "script", "style", "iframe", "object", "embed", "svg", "math", "form", "template",
    "noscript", "textarea", "xmp", "title",
  ],
  allowCommentTag: false,
  // Links are rebuilt here: href only when safeHref passes, target/rel only ever ours.
  onTag(tag, html, options) {
    if (tag !== "a" || options.isClosing) return undefined;
    const m = /\shref="([^"]*)"/.exec(html);
    if (!m) return "<a>";
    const href = m[1]!.replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
    if (!safeHref(href)) return "<a>";
    return `<a href="${escapeAttrValue(href)}" target="_blank" rel="noopener noreferrer">`;
  },
});

/** Markdown source to sanitized HTML. */
export function renderMarkdown(src: string): string {
  return filter.process(md.render(src));
}

export function Markdown(props: { source: string }) {
  return <div class="markdown" innerHTML={renderMarkdown(props.source)} />;
}
