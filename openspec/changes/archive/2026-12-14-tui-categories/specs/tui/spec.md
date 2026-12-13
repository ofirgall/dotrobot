# Spec Delta

## ADDED Requirements

### Requirement: Categories in the Packages panel
When the repo has category folders under `packages/`, the Packages list SHALL show each top-level category as a folder row with its package count, and the number of its packages that need attention when that is not zero. Packages with no category SHALL be listed beside the folders. Opening a folder SHALL drill in through the columns, showing its subfolders and its packages in the usual state sections.

#### Scenario: Folder rows
- **WHEN** `packages/cli/` holds 40 packages, 2 of them outdated
- **THEN** the Packages list shows a `cli/` row with `40 packages` and `2 need attention`

#### Scenario: Drill into a nested category
- **WHEN** the user opens `desktop/`, then `linux/`
- **THEN** the breadcrumb reads `Packages › desktop › linux` and the list shows the packages of `packages/desktop/linux/` and its subfolders

#### Scenario: Flat repo
- **WHEN** the repo has no category folders
- **THEN** the Packages list looks as it did before categories existed

### Requirement: Attention stays at the top level
The top-level Packages list SHALL keep a "Needs attention" section listing every package that needs attention, from every folder, each with its category shown.

#### Scenario: Outdated package in a folder
- **WHEN** `ripgrep` in `packages/cli/` is outdated
- **THEN** the top-level list shows `ripgrep` under "Needs attention" with its category `cli`, and it is also listed inside `cli/`

### Requirement: Categories in the Bundles panel
When the repo has category folders under `bundles/`, the Bundles list SHALL show them as folder rows with their bundle count, and opening a folder SHALL show its bundles in the "Applies here" and "Not on this machine" sections.

#### Scenario: Bundle folder
- **WHEN** `bundles/mac/` holds `mac-desktop` and `mac-extra`
- **THEN** the Bundles list shows a `mac/` row with `2 bundles`, and opening it lists both bundles

### Requirement: Filter searches inside folders
A filter typed on a Packages or Bundles list SHALL match the items in every folder below that list, shown in one flat list with each item's category, and SHALL also match folder names.

#### Scenario: Filter from the top level
- **WHEN** the user types `/rip` on the top-level Packages list and `ripgrep` lives in `packages/cli/`
- **THEN** `ripgrep` is shown with its category `cli`

### Requirement: Package details show the folder
A package's details SHALL show its directory in the repo when the package sits in a category folder. A package at the top level of `packages/` SHALL show no directory line, so flat repos look as before.

#### Scenario: Nested package
- **WHEN** the user opens `ripgrep`, which lives in `packages/cli/ripgrep/`
- **THEN** the details header shows `packages/cli/ripgrep`

#### Scenario: Top-level package
- **WHEN** the user opens `git`, which lives in `packages/git/`
- **THEN** the details show no directory line

### Requirement: Unselected packages in folders
Packages that no bundle on this machine uses SHALL be listed dimmed in their folder, in a "Not used on this machine" section, and counted in the folder's package count. They SHALL NOT appear in "Needs attention" and do not count toward attention.

#### Scenario: Linux folder on a Mac
- **WHEN** the user opens `desktop/` on a Mac and `packages/desktop/linux/` holds 9 packages only the `linux` bundle uses
- **THEN** a `linux/` folder row shows `9 packages`, and inside it the 9 packages are listed dimmed under "Not used on this machine"

### Requirement: Category column fits
In the top-level "Needs attention" section, the category column SHALL be as wide as the longest category shown, so categories are not cut; the version text is shortened first when space is short.

#### Scenario: Nested category at 140 columns
- **WHEN** `neovim` in `packages/editor/nvim/` needs attention and the list is 140 columns wide
- **THEN** its category reads `editor/nvim` in full
