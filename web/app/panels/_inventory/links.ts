// Addresses of package, bundle, file and todo pages, shared by the inventory panels.
export const packageHref = (name: string) => `/packages/${encodeURIComponent(name)}`;
export const bundleHref = (name: string) => `/bundles/${encodeURIComponent(name)}`;
export const filesHref = (dst: string) => `/files?path=${encodeURIComponent(dst)}`;
/** Todo ids contain `/`, which the Todo view keeps in its path. */
export const todoHref = (id: string) => `/todo/${id.split("/").map(encodeURIComponent).join("/")}`;
