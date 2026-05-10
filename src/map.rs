use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::{
    binary::Reader,
    content::ContentReport,
    msav::{Region, expected_region_names},
};

const MAX_REASONABLE_TILES: usize = 2_000_000;
const HAS_ENTITY: u8 = 0b001;
const HAS_OLD_DATA: u8 = 0b010;
const HAS_NEW_DATA: u8 = 0b100;

#[derive(Debug, Serialize)]
pub struct MapReport {
    pub region_label: String,
    pub width: u16,
    pub height: u16,
    pub tiles: usize,
    pub floors: Vec<CountEntry>,
    pub ores: Vec<CountEntry>,
    pub blocks: Vec<CountEntry>,
    pub building_chunks: usize,
    pub non_building_entity_chunks: usize,
    pub data_tiles: usize,
    pub parsed_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct CountEntry {
    pub id: i16,
    pub name: String,
    pub count: usize,
}

pub fn find_map_region(
    version: i32,
    regions: &[Region],
    content: &ContentReport,
    warnings: &mut Vec<String>,
) -> Option<MapReport> {
    let preferred = expected_region_names(version)
        .iter()
        .position(|name| *name == "map")
        .and_then(|index| regions.get(index));

    if let Some(region) = preferred {
        match parse_map_region(version, region, content) {
            Ok(map) => return Some(map),
            Err(err) => warnings.push(format!(
                "{} is not a parsed map region: {err}",
                region.label
            )),
        }
    }

    for region in regions.iter().skip(2) {
        if Some(region.offset) == preferred.map(|candidate| candidate.offset)
            || region.data.len() < 4
        {
            continue;
        }
        match parse_map_region(version, region, content) {
            Ok(map) => return Some(map),
            Err(err) => warnings.push(format!(
                "{} is not a parsed map region: {err}",
                region.label
            )),
        }
    }
    None
}

pub fn parse_map_region(
    version: i32,
    region: &Region,
    content: &ContentReport,
) -> Result<MapReport> {
    let mut input = Reader::new(&region.data);
    let width = input.u16()?;
    let height = input.u16()?;
    let tiles = width as usize * height as usize;
    if width == 0 || height == 0 || tiles > MAX_REASONABLE_TILES {
        bail!("implausible dimensions {width}x{height}");
    }

    let (floors, ores) = read_floor_overlay_pass(&mut input, tiles)?;
    let (blocks, building_chunks, non_building_entity_chunks, data_tiles) =
        read_block_pass(&mut input, version, tiles)?;

    Ok(MapReport {
        region_label: region.label.clone(),
        width,
        height,
        tiles,
        floors: top_counts(floors, content, "block"),
        ores: top_counts(ores, content, "block"),
        blocks: top_counts(blocks, content, "block"),
        building_chunks,
        non_building_entity_chunks,
        data_tiles,
        parsed_bytes: input.position(),
    })
}

fn read_floor_overlay_pass(
    input: &mut Reader<'_>,
    tiles: usize,
) -> Result<(BTreeMap<i16, usize>, BTreeMap<i16, usize>)> {
    let mut floors = BTreeMap::<i16, usize>::new();
    let mut ores = BTreeMap::<i16, usize>::new();
    let mut consumed = 0usize;

    while consumed < tiles {
        let floor = input.i16()?;
        let ore = input.i16()?;
        let run = input.u8()? as usize + 1;
        if consumed + run > tiles {
            bail!("floor RLE overflows tile count");
        }
        *floors.entry(floor).or_default() += run;
        if ore != 0 {
            *ores.entry(ore).or_default() += run;
        }
        consumed += run;
    }

    Ok((floors, ores))
}

fn read_block_pass(
    input: &mut Reader<'_>,
    version: i32,
    tiles: usize,
) -> Result<(BTreeMap<i16, usize>, usize, usize, usize)> {
    let mut blocks = BTreeMap::<i16, usize>::new();
    let mut building_chunks = 0usize;
    let mut non_building_entity_chunks = 0usize;
    let mut data_tiles = 0usize;
    let mut consumed = 0usize;

    while consumed < tiles {
        let block = input.i16()?;
        let packed = input.u8()?;
        let had_entity = packed & HAS_ENTITY != 0;
        let had_data_old = packed & HAS_OLD_DATA != 0;
        let had_data_new = packed & HAS_NEW_DATA != 0;

        if had_data_new {
            input.take(7)?;
            data_tiles += 1;
        }

        let mut is_center = true;
        if had_entity {
            is_center = input.bool()?;
        }

        *blocks.entry(block).or_default() += 1;
        consumed += 1;

        if had_entity {
            if is_center {
                skip_building_chunk(input, version)?;
                building_chunks += 1;
            } else {
                non_building_entity_chunks += 1;
            }
        } else if had_data_old || had_data_new {
            if had_data_old {
                input.u8()?;
                data_tiles += 1;
            }
        } else {
            let run_extra = input.u8()? as usize;
            if consumed + run_extra > tiles {
                bail!("block RLE overflows tile count");
            }
            *blocks.entry(block).or_default() += run_extra;
            consumed += run_extra;
        }
    }

    Ok((
        blocks,
        building_chunks,
        non_building_entity_chunks,
        data_tiles,
    ))
}

fn skip_building_chunk(input: &mut Reader<'_>, version: i32) -> Result<usize> {
    if version <= 9 {
        input.skip_legacy_short_chunk()
    } else {
        input.skip_chunk()
    }
}

fn top_counts(
    counts: BTreeMap<i16, usize>,
    content: &ContentReport,
    content_type: &str,
) -> Vec<CountEntry> {
    let names = content.names_for(content_type);
    let mut entries: Vec<_> = counts
        .into_iter()
        .map(|(id, count)| CountEntry {
            id,
            name: usize::try_from(id)
                .ok()
                .and_then(|index| names.and_then(|values| values.get(index)))
                .cloned()
                .unwrap_or_else(|| format!("#{id}")),
            count,
        })
        .collect();
    entries.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::write_u16;

    #[test]
    fn rejects_floor_runs_that_overflow_tile_count() {
        let mut data = Vec::new();
        write_u16(&mut data, 1);
        write_u16(&mut data, 1);
        write_u16(&mut data, 0);
        write_u16(&mut data, 0);
        data.push(1);
        let region = Region {
            label: "map".to_string(),
            offset: 0,
            data,
        };

        let error = parse_map_region(7, &region, &ContentReport::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("floor RLE overflows"));
    }
}
