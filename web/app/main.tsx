import { Router } from "@solidjs/router";
import { render } from "solid-js/web";
import { client } from "./lib/api.ts";
import { initToken } from "./lib/token.ts";
import { panelRoutes, Shell } from "./shell/Shell.tsx";

// Before the router reads the address: the token leaves the fragment.
initToken();
client.start();

render(() => <Router root={Shell}>{panelRoutes()}</Router>, document.getElementById("root")!);
