//! Runner detection over minimal fixture projects (tests/fixtures/runners/*).

use std::path::PathBuf;

use glint_core::detect::{Confidence, RunnerEvidence, Source, project_runners, runner_for, runners};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/runners").join(name)
}

fn first(name: &str) -> (String, Source, Confidence, Vec<String>) {
    let c = runners(Some(&fixture(name)), &RunnerEvidence::default(), &[], None);
    (c[0].value.clone(), c[0].source, c[0].confidence, c[0].also.clone())
}

#[test]
fn each_fixture_gets_its_runner_from_its_files() {
    for (name, want) in [
        ("pytest-ini", "pytest"),
        ("pyproject-pytest", "pytest"),
        ("tox-pytest", "pytest"),
        ("plain-python", "pytest"),
        ("jest-config", "jest"),
        ("vitest-script", "vitest"),
        ("jest-and-vitest", "vitest"),
        ("nodetest", "node"),
        ("mocha", "mocha"),
        ("phpunit", "phpunit"),
        ("laravel-vitest", "laravel"),
    ] {
        let (v, s, _, _) = first(name);
        assert_eq!((name, v.as_str(), s), (name, want, Source::Project));
    }
}

#[test]
fn confidence_says_when_the_files_are_ambiguous() {
    assert_eq!(first("pytest-ini").2, Confidence::High);
    assert_eq!(first("plain-python").2, Confidence::Medium);
    // The test script settles jest vs vitest; without one both are named.
    let (_, _, c, also) = first("vitest-script");
    assert_eq!(c, Confidence::High);
    assert_eq!(also, vec!["jest".to_owned()]);
    let (_, _, c, also) = first("jest-and-vitest");
    assert_eq!(c, Confidence::Medium);
    assert_eq!(also, vec!["jest".to_owned()]);
}

#[test]
fn a_laravel_app_with_a_frontend_runner_has_both() {
    let root = fixture("laravel-vitest");
    let all: Vec<String> = project_runners(&root).into_iter().map(|d| d.value).collect();
    assert_eq!(all, ["laravel", "vitest"]);
    let c = runners(Some(&root), &RunnerEvidence::default(), &[], None);
    assert_eq!(runner_for(&c, Some("node"), Some(&root)).value, "vitest");
}

#[test]
fn recorded_runs_and_passed_commands_come_before_files() {
    let root = fixture("jest-config");
    let ev = RunnerEvidence { runners: vec![], commands: vec!["npx vitest run".into()] };
    let c = runners(Some(&root), &ev, &[], None);
    assert_eq!((c[0].value.as_str(), c[0].source), ("vitest", Source::Recorded));
    // `npm test` resolves through the project's own test script.
    let ev = RunnerEvidence { runners: vec![], commands: vec!["npm test".into()] };
    let c = runners(Some(&fixture("nodetest")), &ev, &[], None);
    assert_eq!((c[0].value.as_str(), c[0].source), ("node", Source::Recorded));
    // PHPUnit recorded in a Laravel app is a Laravel test.
    let ev = RunnerEvidence { runners: vec!["phpunit".into()], commands: vec![] };
    let c = runners(Some(&fixture("laravel-vitest")), &ev, &[], None);
    assert_eq!((c[0].value.as_str(), c[0].source), ("laravel", Source::Recorded));
}
