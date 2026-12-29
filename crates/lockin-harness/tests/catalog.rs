use std::path::PathBuf;

use lockin_harness::{lint_catalog, load_scenarios, load_vectors, tamper_kinds};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

#[test]
fn good_catalog_is_clean() {
    let scenarios = load_scenarios(&fixture("good/scenarios.toml")).unwrap();
    let vectors = load_vectors(&fixture("good/vectors.toml")).unwrap();
    let kinds = tamper_kinds(&fixture("good/proto")).unwrap();
    assert!(kinds.contains("TAMPER_KIND_SETTINGS_SURFACE"));
    assert!(!kinds.contains("TAMPER_KIND_UNSPECIFIED"));
    assert_eq!(
        lint_catalog(&scenarios, &vectors, &kinds),
        Vec::<String>::new()
    );
}

#[test]
fn bad_catalog_lists_each_problem() {
    let scenarios = load_scenarios(&fixture("bad/scenarios.toml")).unwrap();
    let vectors = load_vectors(&fixture("bad/vectors.toml")).unwrap();
    let kinds = tamper_kinds(&fixture("bad/proto")).unwrap();
    let problems = lint_catalog(&scenarios, &vectors, &kinds);
    assert_eq!(
        problems,
        vec![
            "duplicate scenario id settings".to_string(),
            "duplicate vector id settings".to_string(),
            "vector settings references missing scenario missing".to_string(),
            "vector settings names unknown tamper kind TAMPER_KIND_NOT_A_KIND".to_string(),
            "vector settings status 'nope' is invalid".to_string(),
            "vector empty-covered is covered but has no scenarios".to_string(),
            "vector by-hand is manual but reason is empty".to_string(),
            "vector cant is unbeatable but reason is empty".to_string(),
        ]
    );
}
