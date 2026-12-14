// Edit API (design D8). `web-editor` implements these on top of `dots edit`.
import { apiError } from "./security.ts";

export const EDIT_PATHS = ["/api/edit/open", "/api/edit/read", "/api/edit/write"];

export function editHandler(): Response {
  return apiError(501, "edit-not-available", "Editing is not available yet");
}
