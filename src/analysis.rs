use std::{collections::BTreeMap, collections::BTreeSet, path::Path};

use anyhow::Result;
use serde::Serialize;

use crate::{
    binary::Reader,
    compatibility::{CompatibilityReport, check_compatibility},
    content::{ContentReport, read_content_header},
    map::{MapReport, find_map_region},
    msav::read_msav,
};

#[derive(Debug, Serialize)]
pub struct MsavReport {
    pub path: String,
    pub compressed_bytes: usize,
    pub inflated_bytes: usize,
    pub version: i32,
    pub regions: Vec<RegionReport>,
    pub meta: BTreeMap<String, String>,
    pub content: ContentReport,
    pub compatibility: Option<CompatibilityReport>,
    pub map: Option<MapReport>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RegionReport {
    pub label: String,
    pub offset: usize,
    pub length: usize,
}

pub fn parse_file(
    path: &Path,
    content_root: Option<&Path>,
    available_content: Option<&BTreeSet<String>>,
) -> Result<MsavReport> {
    let parsed = read_msav(path)?;
    let mut warnings = Vec::new();
    let meta = parsed
        .region_data(0)
        .map(read_string_map)
        .transpose()?
        .unwrap_or_default();

    let mut content = ContentReport::default();
    if let Some(region) = parsed.region_data(1) {
        match read_content_header(region) {
            Ok(parsed) => content = parsed,
            Err(err) => warnings.push(format!("content header: {err:#}")),
        }
    }

    let compatibility = match (content_root, available_content) {
        (Some(root), Some(names)) => Some(check_compatibility(root, names, &content)),
        _ => None,
    };

    let region_views = parsed.region_views();
    let map = find_map_region(parsed.version, &region_views, &content, &mut warnings);

    Ok(MsavReport {
        path: path.display().to_string(),
        compressed_bytes: parsed.compressed_bytes,
        inflated_bytes: parsed.inflated_bytes,
        version: parsed.version,
        regions: parsed
            .regions
            .iter()
            .map(|region| RegionReport {
                label: region.label.clone(),
                offset: region.offset,
                length: region.len(),
            })
            .collect(),
        meta,
        content,
        compatibility,
        map,
        warnings,
    })
}

fn read_string_map(data: &[u8]) -> Result<BTreeMap<String, String>> {
    let mut input = Reader::new(data);
    let size = input.u16()? as usize;
    let mut map = BTreeMap::new();
    for _ in 0..size {
        map.insert(input.utf()?, input.utf()?);
    }
    Ok(map)
}
