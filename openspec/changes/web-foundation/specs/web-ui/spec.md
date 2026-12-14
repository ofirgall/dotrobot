# Spec Delta

## Purpose

Defines `dots web`, a local browser interface to the whole setup: how it starts, who may talk to it, how it gets data and runs commands through the CLI contract, how open pages stay current, and the extension points its panels plug into.

## ADDED Requirements

### Requirement: Parity with the CLI
Everything the web UI displays SHALL come from data that some `dots <command> --json` report contains, and every action it performs SHALL be a `dots` command. The web server SHALL NOT read or write the repo, the state dir or managed files itself.

#### Scenario: Data comes from a report
- **WHEN** the Home page shows "3 things need attention"
- **THEN** that headline and its items come from the `--json` reports the server fetched, and from nothing else

#### Scenario: An action is a dots command
- **WHEN** the user marks a todo done in the page
- **THEN** the server runs `dots todo done <id>` and the page shows that command line and its result's headline

### Requirement: Bun is required for dots web only
`dots web` SHALL require `bun` version 1.2 or later on PATH. When `bun` is missing it SHALL exit 1 with error code `bun-missing` and a hint naming how to install Bun; when it is older it SHALL exit 1 with `bun-too-old`, naming the found and required versions. No other command SHALL need Bun.

#### Scenario: Bun missing
- **WHEN** `dots web` runs and no `bun` is on PATH
- **THEN** it exits 1, the error code is `bun-missing`, and the hint says how to install Bun

#### Scenario: Other commands unaffected
- **WHEN** `bun` is not installed and `dots status` runs
- **THEN** it behaves exactly as before

### Requirement: Built without the web app
A `dots` binary built without the web bundle SHALL refuse `dots web` with exit 1 and error code `web-not-built`, with a hint that the binary must be built with Bun installed.

#### Scenario: Source build without Bun
- **WHEN** `dots` was built on a machine without Bun and `dots web` runs
- **THEN** it exits 1 with `web-not-built`

### Requirement: Web app matches the dots version
`dots web` SHALL run the web app embedded in the same `dots` binary, never one from another dots version. The app it runs SHALL call back into that same `dots` binary.

#### Scenario: Upgraded dots
- **WHEN** `dots` is upgraded and `dots web` runs
- **THEN** the page served is the one built with the new version, and the version shown in the page matches `dots --version`

### Requirement: Launching and the address
`dots web` SHALL start the server in the foreground, print the page address (including the access token) on stderr, and open it in the default browser unless `--no-open` is given or no browser can be opened. `--port <n>` SHALL choose the port; otherwise a free port is chosen. SIGINT or SIGTERM SHALL stop the server and exit 0.

#### Scenario: Default launch
- **WHEN** `dots web` runs
- **THEN** it prints `http://127.0.0.1:<port>/#t=<token>`, opens that address, and keeps running until interrupted

#### Scenario: Port taken
- **WHEN** `dots web --port 7000` runs and the port is in use
- **THEN** it exits 1 with error code `port-in-use`

### Requirement: One server per repo and machine
While a `dots web` server runs for a repo, machine config and home, another `dots web` for the same SHALL open the running server's address and exit 0, unless `--port` asks for a different port. A record of a server that is no longer running SHALL be ignored and replaced.

#### Scenario: Second launch
- **WHEN** `dots web` is already running and `dots web` runs again in another terminal
- **THEN** the second opens the running server's address and exits 0

### Requirement: Local access only
The server SHALL listen on 127.0.0.1 only. It SHALL reject with 403 any request whose Host header is not `127.0.0.1:<port>` or `localhost:<port>`, and any request carrying an Origin header that is not the page's own origin.

#### Scenario: DNS rebinding
- **WHEN** a request arrives with `Host: evil.example:<port>`
- **THEN** the server answers 403 and runs nothing

### Requirement: Access token
Every API request and WebSocket connection SHALL carry the launch's random token (at least 128 bits), and requests without it or with a wrong one SHALL get 401. The page SHALL take the token from the address fragment, so it is never sent in a URL to the server.

#### Scenario: Missing token
- **WHEN** a process on the machine calls the query API without the token
- **THEN** the server answers 401 and runs nothing

### Requirement: Actions only by POST
Requests that run a command that can change something SHALL be accepted only as POST with a JSON body; any other method SHALL get 405.

#### Scenario: GET to the run API
- **WHEN** a GET request is sent to the run API
- **THEN** the server answers 405

### Requirement: Content-Security-Policy
Every page response SHALL carry a Content-Security-Policy that allows scripts, styles and connections only from the page's own origin, no inline scripts and no framing.

#### Scenario: Inline script blocked
- **WHEN** rendered content contains an inline `<script>`
- **THEN** the browser does not run it, because the policy forbids inline scripts

### Requirement: Only known commands
The query API SHALL run only read commands (such as `status`, `todo`, `log`, `facts`, `outdated`, `sources`, `doctor`, `lint`, `show`, `why`, `which`, `diff`, `plan`, `override list`, `override diff`, `config list`) and the run API only the commands the panels offer. Any other command SHALL be refused with 400 and error code `command-not-allowed`.

#### Scenario: Arbitrary command refused
- **WHEN** the query API is asked to run `remove ripgrep`
- **THEN** it answers 400 with `command-not-allowed` and runs nothing

### Requirement: Global options carry over
Every command the server runs SHALL carry the `--home`, `--machine-config` and `--offline` options `dots web` was started with.

#### Scenario: Alternate home
- **WHEN** `dots web --home /tmp/h` runs and the page loads Home
- **THEN** the `status` it shows is the one for `/tmp/h`

### Requirement: Cached and shared queries
The server SHALL keep the last report of each query and answer from it immediately, marking how old it is. Identical queries running at the same time SHALL share one `dots` process. A refresh SHALL run the query again with `--refresh` where the command accepts it.

#### Scenario: Two tabs
- **WHEN** two pages request `status --all` at the same moment
- **THEN** one `dots status --all --json` process runs and both get its report

### Requirement: Live invalidation
When files in the repo, the state dir or `machine.toml` change, or a command run by the server finishes, the server SHALL tell every open page within one second that its data is stale, and pages SHALL refetch the data they show without user action.

#### Scenario: Edited outside the browser
- **WHEN** the page shows a package and its `package.toml` is saved in an editor
- **THEN** the page shows the updated package without a reload

#### Scenario: Apply in a terminal
- **WHEN** `dots apply` finishes in a terminal while the page is open
- **THEN** Home updates to the new state on its own

### Requirement: Disconnected server
When the page loses its connection to the server it SHALL keep showing its data marked as possibly out of date, say that the server is not reachable, and reconnect on its own, refetching once reconnected.

#### Scenario: Server stopped
- **WHEN** `dots web` is interrupted while the page is open
- **THEN** the page says the server is not reachable and keeps its last data visible

### Requirement: Navigation and attention counts
The page SHALL offer Home, Bundles, Packages, Files, Todo, History, Sources, Machine and Overrides, each with a count of items that need attention (left out when zero). Each SHALL have its own address, so it can be bookmarked, reloaded and opened in another tab.

#### Scenario: Deep link
- **WHEN** the address `/packages` is reloaded
- **THEN** the Packages view opens directly

### Requirement: Home dashboard
Home SHALL answer first with a headline ("All good" or "N things need attention"), then show, leaving out empty sections: problems (load and lint errors, failed steps of the most recent apply, doctor failures), packages with updates and bundles behind their source, todos left, files that need attention, and a one-line count of everything that is ok.

#### Scenario: All good
- **WHEN** nothing needs attention
- **THEN** Home shows "All good" and the ok count, and no empty sections

### Requirement: Broken repo still opens
When the repo fails to load, the page SHALL open on Home and list the load errors as problems, each with its file and line; views that need the model SHALL show the load error instead of their content.

#### Scenario: TOML syntax error
- **WHEN** a `package.toml` has a syntax error and the page opens
- **THEN** Home lists the error with its file and line

### Requirement: Readable states
States SHALL use the shared state vocabulary with symbol and word, never color alone. Errors SHALL be shown as sentences with the error code in their details.

#### Scenario: Drift without color
- **WHEN** a file has drifted
- **THEN** its row shows the drift symbol and the word, not only a color

### Requirement: Panels plug into one registry
Every view SHALL be registered once with its address, title, order and attention count, and the navigation SHALL be built from that registry. A view that is not built yet SHALL say so in place of its content.

#### Scenario: Placeholder panel
- **WHEN** the Files view has not been built and the user opens it
- **THEN** it says that this view is not available yet, and the navigation still lists it

### Requirement: Running commands from the page
The page SHALL run actions through one run API that accepts a `dots` argument list, runs at most one action at a time, and reports the command line, its result's headline and its exit code. A second action while one runs SHALL be refused with error code `busy`.

#### Scenario: Concurrent action
- **WHEN** an apply is running and the user marks a todo done
- **THEN** the second action is refused with `busy` and the page says an action is running

### Requirement: Editing entry point
The page SHALL offer editing through one edit entry point given a target (a package, a file of a package, a bundle, an override address, a todo id or `machine`). Until editing is available, it SHALL say that editing is not available yet.

#### Scenario: Editing not yet available
- **WHEN** the user asks to edit a package before editing is available
- **THEN** the page says editing is not available yet and nothing is written
