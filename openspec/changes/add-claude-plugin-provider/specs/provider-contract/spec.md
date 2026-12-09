## MODIFIED Requirements

### Requirement: Built-in providers
v1 SHALL ship these providers:
- `brew`, `apt`, `cargo`, `uv`, `npm`, `git`
- `archive` (alias `github-release`), `font`, `vscode-ext`, `script`
- `winget`, `scoop`, `mas`
- `browser-ext`, `agent-skill`, `claude-plugin`

`pip` SHALL NOT exist as a provider. Python CLIs install through `uv`.

#### Scenario: uv library mode
- **WHEN** a package declares `[providers.uv] kind = "lib", python = "system"`
- **THEN** it installs with uv into the system Python, and that is shown in the plan

#### Scenario: Claude plugin provider
- **WHEN** a package declares `[providers.claude-plugin] marketplace = "prismantis"` and `source = { github = "ofirgall/prismantis" }`
- **THEN** it resolves to the built-in `claude-plugin` provider without `[providers] use`
