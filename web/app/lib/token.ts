// The access token (design D4): `dots web` prints `http://127.0.0.1:<port>/#t=<token>`. The page
// moves the token into sessionStorage and removes it from the address bar, so it does not end up
// in bookmarks, history or screenshots. A reload keeps working from sessionStorage.

export const TOKEN_KEY = "dots.token";

/** The parts of the browser `takeToken` uses; tests pass fakes. */
export type TokenEnv = {
  location: { hash: string; pathname: string; search: string };
  history: { state: unknown; replaceState(state: unknown, unused: string, url: string): void };
  storage: Pick<Storage, "getItem" | "setItem">;
};

/**
 * The token of this page, or undefined when there is none. A `#t=<token>` fragment wins over a
 * stored token, is stored, and is dropped from the address with `history.replaceState`.
 */
export function takeToken(env: TokenEnv): string | undefined {
  const fromHash = new URLSearchParams(env.location.hash.replace(/^#/, "")).get("t");
  if (fromHash) {
    env.storage.setItem(TOKEN_KEY, fromHash);
    env.history.replaceState(env.history.state, "", env.location.pathname + env.location.search);
    return fromHash;
  }
  return env.storage.getItem(TOKEN_KEY) ?? undefined;
}

let current: string | undefined;

/** Read the token from the real page. Call once, before the app renders. */
export function initToken(): string | undefined {
  current = takeToken({ location, history, storage: sessionStorage });
  return current;
}

export const getToken = (): string | undefined => current;
