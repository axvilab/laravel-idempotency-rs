//! The Rust code of the README and of the pages in `docs/` is code of this file, so a page can't
//! show what doesn't compile. `// …` on a page stands for what it leaves out.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use laravel::prelude::*;
use laravel_idempotency::{Fingerprint, Idempotent, Scope};

async fn pay() -> &'static str {
    "paid"
}

fn routes(route: &mut Router) {
    route.post("/payments", pay).middleware(Idempotent::new().required());
}

fn every_setting() -> Idempotent {
    Idempotent::new()
        .required()
        .expires(Duration::from_hours(24))
        .running(Duration::from_secs(60))
        .store("redis")
        .scope(Scope::Caller)
        .fingerprint(Fingerprint::Body)
        .body_limit(1024 * 1024)
}

#[test]
fn the_settings_shown_are_taken() {
    let _ = (routes as fn(&mut Router), every_setting());
}

#[test]
fn the_code_of_the_pages_is_here() {
    let here = squeeze(include_str!("docs.rs"));
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let missing: Vec<_> = pages()
        .iter()
        .chain([&readme])
        .flat_map(|page| blocks(page, "rust").into_iter().map(move |block| (page, block)))
        .filter(|(_, block)| {
            let mut statements = block.split("// …").flat_map(|piece| piece.split(";\n"));
            statements.any(|statement| !here.contains(&squeeze(statement)))
        })
        .map(|(page, block)| format!("{}:\n{block}", page.display()))
        .collect();

    assert!(
        missing.is_empty(),
        "code that isn't in tests/docs.rs:\n\n{}",
        missing.join("\n\n")
    );
}

#[test]
fn links_lead_to_pages() {
    for page in pages() {
        let text = read(&page);
        for link in text
            .split("](")
            .skip(1)
            .filter_map(|rest| rest.split_once(')'))
            .map(|(link, _)| link)
        {
            let file = link.split('#').next().unwrap_or_default();
            if file.is_empty() || link.starts_with("http") {
                continue;
            }
            let target = page.with_file_name(file);
            assert!(target.exists(), "{} links to {link}", page.display());
        }
    }
}

fn pages() -> Vec<PathBuf> {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("docs")];
    let mut pages = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("a folder of docs") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "md") {
                pages.push(path);
            }
        }
    }
    pages
}

fn read(page: &Path) -> String {
    fs::read_to_string(page).expect("a page")
}

fn blocks(page: &Path, language: &str) -> Vec<String> {
    read(page)
        .split(&format!("```{language}\n"))
        .skip(1)
        .filter_map(|rest| rest.split_once("```"))
        .map(|(block, _)| block.to_owned())
        .collect()
}

/// A page may break lines where this file doesn't, and rustfmt adds commas at their ends.
fn squeeze(code: &str) -> String {
    let code: String = code.split_whitespace().collect();
    code.replace(",)", ")")
}
