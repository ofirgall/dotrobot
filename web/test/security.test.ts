import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { start, type Started, TOKEN, VERSION } from "./helpers.ts";

let s: Started;
beforeAll(async () => (s = await start()));
afterAll(() => s.stop());

const bearer = () => ({ authorization: `Bearer ${TOKEN}` });

describe("host and origin", () => {
  test("wrong Host is 403", async () => {
    const r = await s.get("/api/health", { ...bearer(), host: "evil.example:" + s.port });
    expect(r.status).toBe(403);
    expect(await r.json()).toMatchObject({ code: "forbidden-host" });
  });
  test("right Host without port is 403", async () => {
    expect((await s.get("/", { host: "127.0.0.1" })).status).toBe(403);
  });
  test("localhost:<port> is allowed", async () => {
    expect((await s.get("/api/health", { ...bearer(), host: `localhost:${s.port}` })).status).toBe(200);
  });
  test("foreign Origin is 403, own Origin passes", async () => {
    const bad = await s.get("/api/health", { ...bearer(), origin: "http://evil.example" });
    expect(bad.status).toBe(403);
    expect(await bad.json()).toMatchObject({ code: "forbidden-origin" });
    const ok = await s.get("/api/health", { ...bearer(), origin: `http://127.0.0.1:${s.port}` });
    expect(ok.status).toBe(200);
  });
  test("Origin is checked on static files too", async () => {
    expect((await s.get("/", { origin: "http://evil.example" })).status).toBe(403);
  });
});

describe("token", () => {
  test("missing, wrong and wrong-length tokens are 401", async () => {
    expect((await s.get("/api/health")).status).toBe(401);
    expect((await s.get("/api/health", { authorization: "Bearer " + "b".repeat(64) })).status).toBe(401);
    expect((await s.get("/api/health", { authorization: "Bearer short" })).status).toBe(401);
    expect((await s.get("/api/health", { authorization: TOKEN })).status).toBe(401);
    const r = await s.get("/api/health");
    expect(await r.json()).toMatchObject({ code: "unauthorized" });
  });
  test("health answers version and dots path", async () => {
    const r = await s.get("/api/health", bearer());
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual({ version: VERSION, dots: s.fx.fake });
  });
  test("unauthenticated actions run nothing", async () => {
    const r = await fetch(s.url + "/api/run", { method: "POST", body: JSON.stringify({ argv: ["todo", "done", "x"] }) });
    expect(r.status).toBe(401);
    expect(s.fx.calls()).toEqual([]);
  });
  test("static assets and index.html need no token", async () => {
    expect((await s.get("/")).status).toBe(200);
    expect((await s.get("/assets/app.js")).status).toBe(200);
  });
});

describe("methods", () => {
  test("GET to action endpoints is 405, health POST is 405", async () => {
    for (const p of ["/api/query", "/api/run", "/api/edit/open", "/api/edit/read", "/api/edit/write"]) {
      const r = await s.get(p, bearer());
      expect(r.status).toBe(405);
      expect(await r.json()).toMatchObject({ code: "method-not-allowed" });
    }
    expect((await s.post("/api/health", {})).status).toBe(405);
  });
  test("unknown API path is 404 JSON", async () => {
    const r = await s.get("/api/nope", bearer());
    expect(r.status).toBe(404);
    expect(await r.json()).toMatchObject({ code: "not-found" });
  });
});

describe("headers and static files", () => {
  test("HTML carries the exact CSP, nosniff and no-referrer", async () => {
    const r = await s.get("/");
    expect(r.headers.get("content-security-policy")).toBe(
      "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; " +
        `connect-src 'self' ws://127.0.0.1:${s.port} ws://localhost:${s.port}; ` +
        "frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
    );
    expect(r.headers.get("x-content-type-options")).toBe("nosniff");
    expect(r.headers.get("referrer-policy")).toBe("no-referrer");
    expect(r.headers.get("content-type")).toContain("text/html");
  });
  test("non-HTML responses have nosniff too", async () => {
    const r = await s.get("/assets/app.js");
    expect(r.headers.get("x-content-type-options")).toBe("nosniff");
  });
  test("deep links without an extension get index.html with the CSP", async () => {
    for (const p of ["/packages", "/packages/ripgrep"]) {
      const r = await s.get(p);
      expect(r.status).toBe(200);
      expect(await r.text()).toContain("<title>dots</title>");
      expect(r.headers.get("content-security-policy")).toContain("default-src 'self'");
    }
  });
  test("missing asset is 404, not index.html", async () => {
    expect((await s.get("/assets/missing.js")).status).toBe(404);
  });
  test("path traversal is rejected", async () => {
    for (const p of ["/../secret.txt", "/%2e%2e/secret.txt", "/assets/%2e%2e/%2e%2e/secret.txt", "/..%2fsecret.txt"]) {
      const r = await s.get(p);
      expect(r.status).not.toBe(200);
      expect(await r.text()).not.toContain("secret");
    }
    // The client normalizes plain `..`; send it raw instead.
    const raw = await new Promise<string>((resolve) => {
      let out = "";
      void Bun.connect({
        hostname: "127.0.0.1",
        port: s.port,
        socket: {
          open(sock) {
            sock.write(`GET /../secret.txt HTTP/1.1\r\nHost: 127.0.0.1:${s.port}\r\nConnection: close\r\n\r\n`);
          },
          data(_sock, d) {
            out += d.toString();
          },
          close() {
            resolve(out);
          },
        },
      });
    });
    expect(raw).not.toContain("secret");
  });
});
