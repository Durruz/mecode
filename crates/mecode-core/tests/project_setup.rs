//! Подготовка проекта наследуется вложенными папками и проверяется до запуска.

use std::collections::BTreeMap;

use mecode_core::model::ProjectContext;

#[test]
fn setup_is_merged_from_the_most_specific_project() {
    let mut contexts = BTreeMap::new();
    contexts.insert(
        r"D:\work".to_string(),
        ProjectContext { setup: "npm ci".into(), ..Default::default() },
    );
    contexts.insert(
        r"D:\work\app".to_string(),
        ProjectContext { setup: "cargo fetch".into(), ..Default::default() },
    );
    let merged = ProjectContext::merged_for(&contexts, std::path::Path::new(r"D:\Work\app\src"));
    assert_eq!(merged.setup, "cargo fetch");
}

#[test]
fn setup_rejects_multiline_and_oversized_commands() {
    let mut context = ProjectContext { setup: "line\nbreak".into(), ..Default::default() };
    assert!(context.validate().is_err());
    context.setup = "x".repeat(4_001);
    assert!(context.validate().is_err());
}
