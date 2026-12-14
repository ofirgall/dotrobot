# Spec Delta

## MODIFIED Requirements

### Requirement: Editing entry point
The page SHALL offer editing through one edit entry point given a target (a package, a file of a package, a bundle, an override address, a todo id or `machine`). Each place that offers editing SHALL show an Edit button whose menu offers "Edit here" and "Open in editor"; the button itself SHALL do the default from `ui.toml` `[web] edit`.

#### Scenario: Default mode
- **WHEN** `ui.toml` has no `[web] edit` and the user clicks Edit on a package
- **THEN** the package's `package.toml` opens in the page's editor

#### Scenario: Menu choice
- **WHEN** the user picks "Open in editor" from the Edit menu
- **THEN** the external editor opens the file, whatever the default is

## ADDED Requirements

### Requirement: Edit here
"Edit here" SHALL open the target's file at the address `/edit/<target>`, with the content `dots edit <target> --json` returns, highlighted for TOML, Markdown, JSON and YAML and shown as plain text otherwise. A target whose file does not exist yet (such as a new override) SHALL open with the scaffold `dots edit` returns, and say that the file will be created on save.

#### Scenario: Deep link
- **WHEN** the address `/edit/ghostty:config/macos` is opened
- **THEN** that file opens in the editor

#### Scenario: New override
- **WHEN** the user edits an override address that has no file yet
- **THEN** the editor shows the scaffold and says the file will be created on save

### Requirement: Saving through dots
Saving (the Save button, Cmd-S or Ctrl-S) SHALL write only through `dots edit <target> --write --expect <sha>`, with the content the file had when it was opened or last saved as the expected version. After a save the page SHALL show the lint problems `dots edit` reports, each at its line, or that the file has none.

#### Scenario: Save with a lint error
- **WHEN** the user saves a `package.toml` with an unknown key
- **THEN** the file is written, and the unknown-key problem is shown at its line with its message and code

### Requirement: Save conflicts
When `dots edit` refuses a save with `edit-conflict`, the page SHALL keep the user's text and offer: reload (discard my changes), keep mine (save over the file on disk), or show a diff between the two. Keep mine SHALL save with the version now on disk as the expected one.

#### Scenario: File changed elsewhere
- **WHEN** the file was saved in another editor after it was opened here, and the user saves
- **THEN** nothing is overwritten, and the page offers reload, keep mine and diff

### Requirement: Changes on disk while editing
When the open file changes on disk, the page SHALL reload it quietly if there are no unsaved changes, and otherwise show a banner offering reload, keep mine and diff, without losing the user's text.

#### Scenario: Unsaved changes and an outside edit
- **WHEN** the user has unsaved changes and the file is changed on disk
- **THEN** a banner appears with reload, keep mine and diff, and the user's text stays in the editor

### Requirement: Unsaved changes guard
Leaving the editor, navigating away or closing the tab with unsaved changes SHALL ask for confirmation first, with "stay" as the default.

#### Scenario: Navigate away
- **WHEN** the user has unsaved changes and clicks Packages in the navigation
- **THEN** the page asks before leaving, and staying keeps the text

### Requirement: Open in editor
"Open in editor" SHALL start the `ui.toml` `[web] editor` command with the target's file path added as the last argument, without a shell, or open the file with the system's default app for text files when no editor is set. It SHALL report when the editor could not be started.

#### Scenario: Configured editor
- **WHEN** `[web] editor = "code"` and the user opens a package in the editor
- **THEN** `code <path of package.toml>` starts, and the page updates when the file is saved there

#### Scenario: Editor missing
- **WHEN** `[web] editor` names a program that is not installed
- **THEN** the page says the editor could not be started, naming the command

### Requirement: Editor keeps the security policy
Using the editor SHALL NOT require allowing inline scripts or `eval`. Inline styles SHALL be allowed only through a per-response nonce.

#### Scenario: No inline script allowance
- **WHEN** the editor page is loaded
- **THEN** the Content-Security-Policy still forbids inline scripts and `eval`, and the browser reports no policy violations
