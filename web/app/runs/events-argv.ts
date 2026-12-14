/** The commands that stream events (docs/events.md). A client copy of `usesEvents` in server/runs.ts. */
export function usesEvents(argv: readonly string[]): boolean {
  const c = argv[0];
  return c === "apply" || c === "upgrade" || c === "restore" || (c === "todo" && argv[1] === "check");
}
