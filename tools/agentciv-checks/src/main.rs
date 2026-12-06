use std::env;
use std::path::Path;
use std::process::ExitCode;

use agentciv_checks::{
    check_advisory_exceptions, check_bulletin_config, check_cbom, check_docs, check_docs_index,
    check_inventory, check_notices, check_release_builds, check_release_keys,
    check_research_fixtures, check_research_library, check_schemas, check_signed_request_vectors,
    check_workflows,
};

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut issues = Vec::new();
    match check_bulletin_config(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("bulletin configuration check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_docs(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("documentation check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_docs_index(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("documentation index check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_research_library(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("research library check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_schemas(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("schema check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_inventory(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("conformance inventory check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_research_fixtures(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("research fixture check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_notices(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("release notice inventory check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_signed_request_vectors(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("signed-request vector check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_release_builds(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("release build check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_release_keys(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("release key set check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_workflows(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("workflow check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_advisory_exceptions(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("RustSec exception check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    match check_cbom(&root) {
        Ok(found) => issues.extend(found),
        Err(error) => {
            eprintln!("CBOM check failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    if issues.is_empty() {
        println!(
            "Documentation, documentation index, research library, schema, conformance inventory, research fixture, signed-request vector, bulletin configuration, release notice inventory, release build, release key set, workflow, RustSec exception, and CBOM checks passed."
        );
        ExitCode::SUCCESS
    } else {
        for issue in issues {
            eprintln!("{issue}");
        }
        ExitCode::FAILURE
    }
}
