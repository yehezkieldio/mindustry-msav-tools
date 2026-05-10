use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::binary::{Reader, write_u16, write_utf};

pub const CONTENT_TYPES: [&str; 18] = [
    "item",
    "block",
    "mech_UNUSED",
    "bullet",
    "liquid",
    "status",
    "unit",
    "weather",
    "effect_UNUSED",
    "sector",
    "loadout_UNUSED",
    "typeid_UNUSED",
    "error",
    "planet",
    "ammo_UNUSED",
    "team",
    "unitCommand",
    "unitStance",
];

#[derive(Debug, Clone, Default, Serialize)]
pub struct ContentReport {
    pub mapped_types: usize,
    pub types: BTreeMap<String, Vec<String>>,
    #[serde(skip)]
    sections: Vec<ContentSection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ContentSection {
    type_id: u8,
    type_name: String,
    names: Vec<String>,
}

impl ContentReport {
    pub fn names_for(&self, content_type: &str) -> Option<&[String]> {
        self.types.get(content_type).map(Vec::as_slice)
    }
}

pub fn read_content_header(data: &[u8]) -> Result<ContentReport> {
    let mut input = Reader::new(data);
    let mapped = input.u8()? as usize;
    let mut report = ContentReport {
        mapped_types: mapped,
        types: BTreeMap::new(),
        sections: Vec::with_capacity(mapped),
    };

    for _ in 0..mapped {
        let type_id = input.u8()?;
        let type_index = type_id as usize;
        let type_name = CONTENT_TYPES
            .get(type_index)
            .map(|value| (*value).to_string())
            .unwrap_or_else(|| format!("content_type_{type_index}"));
        let total = input.u16()? as usize;
        let mut names = Vec::with_capacity(total);
        for _ in 0..total {
            names.push(input.utf()?);
        }

        report.types.insert(type_name.clone(), names.clone());
        report.sections.push(ContentSection {
            type_id,
            type_name,
            names,
        });
    }

    Ok(report)
}

pub fn write_content_header(
    report: &ContentReport,
    replacements: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.push(
        report
            .sections
            .len()
            .try_into()
            .context("too many mapped content types")?,
    );

    for section in &report.sections {
        out.push(section.type_id);
        write_u16(
            &mut out,
            section
                .names
                .len()
                .try_into()
                .context("too many names in content type")?,
        );
        for name in &section.names {
            let rewritten = replacements.get(name).unwrap_or(name);
            write_utf(&mut out, rewritten)?;
        }
    }

    Ok(out)
}

pub fn parse_replacements(values: &[String]) -> Result<HashMap<String, String>> {
    let mut replacements = HashMap::new();
    for value in values {
        let Some((from, to)) = value.split_once('=') else {
            bail!("replacement must be OLD=NEW, got {value:?}");
        };
        if from.is_empty() || to.is_empty() {
            bail!("replacement must have non-empty OLD and NEW values, got {value:?}");
        }
        replacements.insert(from.to_string(), to.to_string());
    }
    Ok(replacements)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_header() -> Vec<u8> {
        let mut out = Vec::new();
        out.push(2);
        out.push(6);
        write_u16(&mut out, 1);
        write_utf(&mut out, "dagger").unwrap();
        out.push(0);
        write_u16(&mut out, 2);
        write_utf(&mut out, "copper").unwrap();
        write_utf(&mut out, "lead").unwrap();
        out
    }

    #[test]
    fn content_header_writes_original_section_order() {
        let original = sample_header();
        let report = read_content_header(&original).unwrap();

        let rewritten = write_content_header(&report, &HashMap::new()).unwrap();

        assert_eq!(rewritten, original);
    }

    #[test]
    fn replacements_do_not_reorder_sections() {
        let report = read_content_header(&sample_header()).unwrap();
        let replacements = HashMap::from([("dagger".to_string(), "mace".to_string())]);

        let rewritten = write_content_header(&report, &replacements).unwrap();
        let reparsed = read_content_header(&rewritten).unwrap();

        assert_eq!(reparsed.sections[0].type_name, "unit");
        assert_eq!(reparsed.sections[0].names, ["mace"]);
        assert_eq!(reparsed.sections[1].type_name, "item");
    }
}
