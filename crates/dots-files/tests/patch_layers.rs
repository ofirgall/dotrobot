//! `*.patch` layers and frontmatter overrides (the engine behind `agent-skill`).

mod common;

use common::*;
use dots_files::*;
use serde_json::json;

const SKILL: &str = "---\nname: demo\ndescription: A demo\nallowed-tools:\n  - Bash\n  - Read\nmodel: opus\n---\n# Demo\n\nStep one.\nStep two.\n";

#[test]
fn a_patch_layer_changes_the_body_and_nothing_else() {
    let e = env();
    e.write("l/SKILL.md", SKILL);
    e.write(
        "l/SKILL.md.patch",
        "--- a/SKILL.md\n+++ b/SKILL.md\n@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    let f = e.file(
        "pkg",
        "SKILL.md",
        &["l/SKILL.md", "l/SKILL.md.patch"],
        "markdown",
    );
    let out = render_layers(&f, &e.ctx("r")).unwrap();
    assert!(out.contains("Step 2.\n"), "{out}");
    assert!(!out.contains("Step two."), "{out}");
    assert!(
        out.contains("allowed-tools:\n  - Bash\n  - Read\n"),
        "{out}"
    );
}

#[test]
fn a_stale_patch_fails_naming_the_patch_and_hunk_and_writes_nothing() {
    let e = env();
    e.write(
        "l/SKILL.md",
        &SKILL.replace("Step two.", "Step 2, rewritten."),
    );
    let patch = e.write(
        "l/SKILL.md.patch",
        "@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    let f = e.file(
        "pkg",
        "SKILL.md",
        &["l/SKILL.md", "l/SKILL.md.patch"],
        "markdown",
    );
    let d = render_layers(&f, &e.ctx("r")).unwrap_err();
    assert_eq!(d.code, "patch-does-not-apply");
    assert!(
        d.message.contains(&patch.display().to_string()),
        "{}",
        d.message
    );
    assert!(d.message.contains("hunk 1"), "{}", d.message);
    // A plan over it fails the step, and apply creates no file.
    let ctx = e.ctx("r");
    let steps = plan(std::slice::from_ref(&f), &ctx);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].action, Action::Failed);
    assert!(!e.home.join("SKILL.md").exists());
}

#[test]
fn frontmatter_overrides_merge_and_edit_lists() {
    let e = env();
    e.write("l/SKILL.md", SKILL);
    let mut f = e.file("pkg", "SKILL.md", &["l/SKILL.md"], "markdown");
    f.extras.frontmatter = json!({
        "disable-model-invocation": true,
        "allowed-tools": { "remove": ["Bash"] },
    })
    .as_object()
    .unwrap()
    .clone();
    let out = render_layers(&f, &e.ctx("r")).unwrap();
    assert!(out.contains("disable-model-invocation: true"), "{out}");
    assert!(out.contains("- Read") && !out.contains("- Bash"), "{out}");
    assert!(out.contains("model: opus"), "{out}");
    assert!(out.ends_with("# Demo\n\nStep one.\nStep two.\n"), "{out}");
}
