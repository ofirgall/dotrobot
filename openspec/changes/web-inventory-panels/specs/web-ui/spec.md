# Spec Delta

## ADDED Requirements

### Requirement: Packages view sections
The Packages view SHALL list packages in state sections, with a "Needs attention" section first that lists every package needing attention from every category folder, each with its category. Packages no bundle uses on this machine SHALL be listed dimmed in a "Not used on this machine" section and SHALL NOT count toward attention.

#### Scenario: Attention across folders
- **WHEN** `packages/cli/bottom` is outdated
- **THEN** it appears in "Needs attention" at the top level of the Packages view, with `cli` as its category

#### Scenario: Unused package
- **WHEN** a package is in the repo but in no bundle active on this machine
- **THEN** it is shown dimmed under "Not used on this machine" and the Packages attention count does not include it

### Requirement: Category folders in Packages and Bundles
When the repo has category folders, the Packages and Bundles views SHALL show each top-level folder as a row with its item count and, when not zero, its attention count. Opening a folder SHALL show its subfolders and its items, and the folder SHALL be part of the page address. Items without a category SHALL be listed beside the folders. A repo without categories SHALL show plain lists.

#### Scenario: Open a folder by address
- **WHEN** the address `/packages?folder=desktop/linux` is loaded
- **THEN** the view shows the `desktop/linux` folder's subfolders and packages, with a breadcrumb back to `desktop` and Packages

### Requirement: Filter inside folders
A filter typed on the Packages or Bundles view SHALL match items in every folder below the current one, shown in one flat list with each item's category, and SHALL also match folder names. The filter SHALL be kept in the page address.

#### Scenario: Filter from the top
- **WHEN** the user types `rip` on the top-level Packages view
- **THEN** `ripgrep` from the `cli` folder is listed with its category, and reloading the page keeps the filter

### Requirement: Package page
Each package SHALL have its own page at `/packages/<name>` showing, in separate sections: why it is here, conditions with their verdict on this machine, the provider choice and candidates, versions, configuration (each setting's value and where it was set), depends on, needed by (packages and bundles listed separately), files, todos and recent history. When the package is in a category folder, the page SHALL show its directory in the repo.

#### Scenario: Flat package
- **WHEN** a package sits directly in `packages/`
- **THEN** its page shows no directory line

#### Scenario: Unknown package
- **WHEN** the address `/packages/nope` is loaded and no such package exists
- **THEN** the page says the package does not exist, with the CLI's error message and code

### Requirement: Links between items
Every package and bundle named on a package or bundle page (depends on, needed by, includes, included by, provides) SHALL link to that item's page. Files and todos listed on a package page SHALL link to their entries in the Files and Todo views.

#### Scenario: Follow needed by
- **WHEN** the user opens the `cli` bundle listed under "needed by" on `/packages/ripgrep`
- **THEN** the `/bundles/cli` page opens

### Requirement: Bundles view and bundle page
The Bundles view SHALL list every bundle with its description, package count and whether it applies on this machine, in "Applies here" and "Not on this machine" sections. A bundle's page at `/bundles/<name>` SHALL show what includes it, what it includes, and each package it provides with its state and, for each package that does not apply here, the plain-language reason.

#### Scenario: Package not on this machine
- **WHEN** a bundle provides `karabiner` and this machine is Linux
- **THEN** the bundle page lists `karabiner` with the reason that it is for macOS only

### Requirement: Apply from a package or bundle page
A package or bundle page SHALL offer to apply just that item. It SHALL first show the plan for that item (`dots plan <name>`), and only after the user confirms SHALL it run `dots apply <name> --yes`. An empty plan SHALL be reported as nothing to do, without running anything.

#### Scenario: Apply a package
- **WHEN** the user asks to apply `ghostty` and the plan has 2 steps
- **THEN** the page shows the 2 steps, and on confirm runs `dots apply ghostty --yes` and shows its command line and headline

#### Scenario: Nothing to do
- **WHEN** the plan for the package is empty
- **THEN** the page says there is nothing to apply and runs no apply

### Requirement: Machine view
The Machine view SHALL show the machine's name, platform chain, tags, and facts with their sources, the bundles active and skipped here, and the packages skipped here, each skipped entry with its plain-language reason.

#### Scenario: Skipped bundle
- **WHEN** a bundle is skipped because it needs the tag `gui`
- **THEN** the Machine view lists it under skipped bundles with that reason

### Requirement: Sources view
The Sources view SHALL list followed upstream sources and copies with an origin, each with how far behind it is, from `dots sources --json`. When that command is not available, the view SHALL say that sharing is not available yet.

#### Scenario: Behind upstream
- **WHEN** a followed source is 3 commits behind
- **THEN** its row shows that it is 3 commits behind
