use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::content::ContentReport;

#[derive(Debug, Serialize)]
pub struct CompatibilityReport {
    pub content_root: String,
    pub available_content: usize,
    pub missing: BTreeMap<String, Vec<String>>,
}

pub fn load_content_names(root: &Path) -> Result<BTreeSet<String>> {
    let content_root = root.join("content");
    let mut names = BTreeSet::new();
    walk(&content_root, &mut |path| {
        let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
            return Ok(());
        };
        if !matches!(ext, "json" | "hjson") {
            return Ok(());
        }
        if let Some(stem) = path.file_stem().and_then(|value| value.to_str()) {
            names.insert(stem.to_string());
            names.insert(format!("exogenesis-{stem}"));
        }
        Ok(())
    })?;
    Ok(names)
}

pub fn check_compatibility(
    root: &Path,
    available_content: &BTreeSet<String>,
    content: &ContentReport,
) -> CompatibilityReport {
    let mut missing = BTreeMap::new();
    for section in content.sections() {
        let unresolved: Vec<_> = section
            .names()
            .iter()
            .filter(|name| !is_known_content_name(name, available_content))
            .cloned()
            .collect();
        if !unresolved.is_empty() {
            missing.insert(section.type_name().to_string(), unresolved);
        }
    }

    CompatibilityReport {
        content_root: root.display().to_string(),
        available_content: available_content.len(),
        missing,
    }
}

fn walk(dir: &Path, visitor: &mut impl FnMut(&Path) -> Result<()>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            walk(&path, visitor)?;
        } else {
            visitor(&path)?;
        }
    }
    Ok(())
}

fn is_known_content_name(name: &str, available_content: &BTreeSet<String>) -> bool {
    if available_content.contains(name) {
        return true;
    }
    if let Some(local) = name.strip_prefix("exogenesis-") {
        return available_content.contains(local);
    }
    if let Some(local) = name.strip_prefix("xguctt-") {
        return available_content.contains(local)
            || available_content.contains(&format!("exogenesis-{local}"));
    }

    // Unprefixed names are often vanilla content. Without a bundled vanilla
    // database, compatibility checks should only fail clearly mod-scoped names.
    !name.contains('-')
}
