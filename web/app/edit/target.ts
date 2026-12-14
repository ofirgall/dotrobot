// The address of an edit target: `/edit/ghostty:config/macos`. Each segment is encoded, but `:`
// stays readable.
export const editHref = (target: string): string =>
  "/edit/" + target.split("/").map(encodeURIComponent).join("/").replace(/%3A/gi, ":");
