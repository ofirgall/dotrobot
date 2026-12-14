// Who may talk to the server (design D4): Host, Origin, token, method, and response headers.
import { timingSafeEqual } from "node:crypto";
import type { ApiError } from "../app/lib/wire.ts";

export function json(status: number, body: unknown, headers?: HeadersInit): Response {
  return Response.json(body, { status, headers });
}

export function apiError(status: number, code: string, message?: string): Response {
  const body: ApiError = message === undefined ? { code } : { code, message };
  return json(status, body);
}

/** Constant-time string comparison; unequal lengths are rejected without comparing. */
export function tokenEquals(given: string, expected: string): boolean {
  const a = Buffer.from(given);
  const b = Buffer.from(expected);
  return a.length === b.length && timingSafeEqual(a, b);
}

/** A fresh per-response nonce: 144 random bits, base64. */
export function newNonce(): string {
  return Buffer.from(crypto.getRandomValues(new Uint8Array(18))).toString("base64");
}

/** Put `<meta name="csp-nonce" content="...">` into an HTML document, first thing in `<head>`. */
export function injectNonce(html: string, nonce: string): string {
  const meta = `<meta name="csp-nonce" content="${nonce}">`;
  const head = /<head(\s[^>]*)?>/i.exec(html);
  if (head) return html.slice(0, head.index + head[0].length) + meta + html.slice(head.index + head[0].length);
  const doc = /<html(\s[^>]*)?>/i.exec(html);
  if (doc) return html.slice(0, doc.index + doc[0].length) + "<head>" + meta + "</head>" + html.slice(doc.index + doc[0].length);
  return meta + html;
}

export function csp(port: number, nonce?: string): string {
  return [
    "default-src 'self'",
    "script-src 'self'",
    nonce ? `style-src 'self' 'nonce-${nonce}'` : "style-src 'self'",
    "img-src 'self' data:",
    `connect-src 'self' ws://127.0.0.1:${port} ws://localhost:${port}`,
    "frame-ancestors 'none'",
    "base-uri 'none'",
    "form-action 'none'",
  ].join("; ");
}

/** Headers of HTML responses (index.html and the SPA fallback); `nonce` is added to `style-src`. */
export function htmlHeaders(port: number, nonce?: string): Record<string, string> {
  return {
    "content-type": "text/html; charset=utf-8",
    "content-security-policy": csp(port, nonce),
    "x-content-type-options": "nosniff",
    "referrer-policy": "no-referrer",
  };
}

/** Headers of every other response. */
export const baseHeaders = {
  "x-content-type-options": "nosniff",
  "referrer-policy": "no-referrer",
};

/** 403 unless Host is `127.0.0.1:<port>` or `localhost:<port>` and any Origin is `http://<Host>`. */
export function checkHostAndOrigin(req: Request, port: number): Response | null {
  const host = req.headers.get("host");
  if (host !== `127.0.0.1:${port}` && host !== `localhost:${port}`) {
    return apiError(403, "forbidden-host", "Host header not allowed");
  }
  const origin = req.headers.get("origin");
  if (origin !== null && origin !== `http://${host}`) {
    return apiError(403, "forbidden-origin", "Origin not allowed");
  }
  return null;
}

/** 401 unless `Authorization: Bearer <token>` matches. */
export function checkBearer(req: Request, token: string): Response | null {
  const auth = req.headers.get("authorization") ?? "";
  const m = /^Bearer (.+)$/.exec(auth);
  if (!m || !tokenEquals(m[1]!, token)) return apiError(401, "unauthorized", "Missing or wrong token");
  return null;
}

/**
 * The subprotocol the browser offered that carries the token (`dots.<token>`), or null. The
 * browser may offer several, comma separated; the server must echo the matching one back.
 */
export function wsProtocol(req: Request, token: string): string | null {
  const offered = (req.headers.get("sec-websocket-protocol") ?? "").split(",").map((s) => s.trim());
  return offered.find((p) => tokenEquals(p, `dots.${token}`)) ?? null;
}
