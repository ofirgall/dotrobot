//! `docs/commands.md` lists every kind of code the review shows: a kind added to `CodeKind`
//! without a row in the table fails here.

use dots_review::CodeKind;

#[test]
fn every_code_kind_has_a_row_in_the_review_table() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let text = std::fs::read_to_string(path).unwrap();
    let start = text
        .find("What is listed, with its file, kind, line count and content hash:")
        .expect("the review table is in docs/commands.md");
    let table: Vec<&str> = text[start..]
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .collect();
    for kind in CodeKind::ALL {
        let row = format!("| `{}` |", kind.word());
        assert!(
            table.iter().any(|l| l.starts_with(&row)),
            "`{}` has no row in the review table:\n{}",
            kind.word(),
            table.join("\n")
        );
    }
    // And nothing in the table that is not a kind.
    for l in table.iter().skip(2) {
        let word = l.trim_start_matches("| `").split('`').next().unwrap();
        assert!(
            CodeKind::ALL.iter().any(|k| k.word() == word),
            "`{word}` in the review table is not a CodeKind"
        );
    }
}

#[test]
fn all_lists_each_kind_once() {
    let mut words: Vec<&str> = CodeKind::ALL.iter().map(|k| k.word()).collect();
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), CodeKind::ALL.len());
}
