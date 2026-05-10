use anyhow::{Result, bail};
use serde::Serialize;

use crate::{
    binary::Reader,
    content::ContentReport,
    msav::{RegionView, expected_region_names},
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
    regions: &[RegionView<'_>],
    content: &ContentReport,
    warnings: &mut Vec<String>,
) -> Option<MapReport> {
    let preferred = expected_region_names(version)
        .iter()
        .position(|name| *name == "map")
        .and_then(|index| regions.get(index));

    if let Some(region) = preferred {
        match parse_map_region(version, *region, content) {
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
        match parse_map_region(version, *region, content) {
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
    region: RegionView<'_>,
    content: &ContentReport,
) -> Result<MapReport> {
    let mut input = Reader::new(region.data);
    let width = input.u16()?;
    let height = input.u16()?;
    let tiles = width as usize * height as usize;
    if width == 0 || height == 0 || tiles > MAX_REASONABLE_TILES {
        bail!("implausible dimensions {width}x{height}");
    }

    let (floors, ores) = read_floor_overlay_pass(&mut input, tiles)?;
    let (blocks, building_chunks, non_building_entity_chunks, data_tiles) =
        read_block_pass(&mut input, version, tiles)?;
    if input.remaining() != 0 {
        bail!("map region has {} trailing bytes", input.remaining());
    }

    Ok(MapReport {
        region_label: region.label.to_string(),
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

fn read_floor_overlay_pass(input: &mut Reader<'_>, tiles: usize) -> Result<(IdCounts, IdCounts)> {
    let mut floors = IdCounts::default();
    let mut ores = IdCounts::default();
    let mut consumed = 0usize;

    while consumed < tiles {
        let floor = input.i16()?;
        let ore = input.i16()?;
        let run = input.u8()? as usize + 1;
        if consumed + run > tiles {
            bail!("floor RLE overflows tile count");
        }
        floors.add(floor, run);
        if ore != 0 {
            ores.add(ore, run);
        }
        consumed += run;
    }

    Ok((floors, ores))
}

fn read_block_pass(
    input: &mut Reader<'_>,
    version: i32,
    tiles: usize,
) -> Result<(IdCounts, usize, usize, usize)> {
    let mut blocks = IdCounts::default();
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

        blocks.add(block, 1);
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
            blocks.add(block, run_extra);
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

fn top_counts(counts: IdCounts, content: &ContentReport, content_type: &str) -> Vec<CountEntry> {
    let names = content.names_for(content_type);
    let mut entries = counts.into_entries(names);
    entries.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    entries
}

#[derive(Default)]
struct IdCounts {
    positive: Vec<usize>,
    negative: Vec<(i16, usize)>,
}

impl IdCounts {
    fn add(&mut self, id: i16, count: usize) {
        if let Ok(index) = usize::try_from(id) {
            if self.positive.len() <= index {
                self.positive.resize(index + 1, 0);
            }
            self.positive[index] += count;
            return;
        }

        match self
            .negative
            .iter_mut()
            .find(|(existing, _)| *existing == id)
        {
            Some((_, total)) => *total += count,
            None => self.negative.push((id, count)),
        }
    }

    fn into_entries(self, names: Option<&[String]>) -> Vec<CountEntry> {
        let mut entries = Vec::with_capacity(
            self.positive.iter().filter(|&&count| count != 0).count() + self.negative.len(),
        );

        entries.extend(
            self.positive
                .into_iter()
                .enumerate()
                .filter(|(_, count)| *count != 0)
                .map(|(id, count)| CountEntry {
                    id: id as i16,
                    name: names
                        .and_then(|values| values.get(id))
                        .cloned()
                        .unwrap_or_else(|| format!("#{id}")),
                    count,
                }),
        );

        entries.extend(self.negative.into_iter().map(|(id, count)| CountEntry {
            id,
            name: format!("#{id}"),
            count,
        }));

        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        binary::{write_u16, write_utf},
        content::read_content_header,
    };

    fn write_i16(out: &mut Vec<u8>, value: i16) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    fn block_content(names: &[&str]) -> ContentReport {
        let mut data = Vec::new();
        data.push(1);
        data.push(1);
        write_u16(&mut data, names.len().try_into().unwrap());
        for name in names {
            write_utf(&mut data, name).unwrap();
        }
        read_content_header(&data).unwrap()
    }

    #[test]
    fn rejects_floor_runs_that_overflow_tile_count() {
        let mut data = Vec::new();
        write_u16(&mut data, 1);
        write_u16(&mut data, 1);
        write_i16(&mut data, 0);
        write_i16(&mut data, 0);
        data.push(1);
        let region = RegionView {
            label: "map",
            offset: 0,
            data: &data,
        };

        let error = parse_map_region(7, region, &ContentReport::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("floor RLE overflows"));
    }

    #[test]
    fn map_counts_use_dense_ids_and_embedded_block_names() {
        let mut data = Vec::new();
        write_u16(&mut data, 2);
        write_u16(&mut data, 1);
        write_i16(&mut data, 1);
        write_i16(&mut data, 0);
        data.push(1);
        write_i16(&mut data, 2);
        data.push(0);
        data.push(1);

        let region = RegionView {
            label: "map",
            offset: 0,
            data: &data,
        };
        let content = block_content(&["air", "stone", "copper-wall"]);

        let report = parse_map_region(10, region, &content).unwrap();

        assert_eq!(report.width, 2);
        assert_eq!(report.height, 1);
        assert_eq!(report.floors[0].name, "stone");
        assert_eq!(report.floors[0].count, 2);
        assert_eq!(report.blocks[0].name, "copper-wall");
        assert_eq!(report.blocks[0].count, 2);
    }

    #[test]
    fn rejects_structurally_plausible_map_prefix_with_trailing_bytes() {
        let mut data = Vec::new();
        write_u16(&mut data, 1);
        write_u16(&mut data, 1);
        write_i16(&mut data, 0);
        write_i16(&mut data, 0);
        data.push(0);
        write_i16(&mut data, 0);
        data.push(0);
        data.push(0);
        data.push(99);

        let region = RegionView {
            label: "extra_0",
            offset: 0,
            data: &data,
        };

        let error = parse_map_region(10, region, &ContentReport::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("trailing bytes"));
    }

    #[test]
    fn id_counts_handle_dense_positive_ids_and_rare_negative_ids() {
        let mut counts = IdCounts::default();
        counts.add(4, 2);
        counts.add(1, 3);
        counts.add(-1, 5);
        counts.add(4, 7);

        let mut entries = counts.into_entries(Some(&[
            "air".to_string(),
            "stone".to_string(),
            "unused".to_string(),
            "unused".to_string(),
            "scrap-wall".to_string(),
        ]));
        entries.sort_by_key(|entry| entry.id);

        assert_eq!(entries[0].id, -1);
        assert_eq!(entries[0].count, 5);
        assert_eq!(entries[1].name, "stone");
        assert_eq!(entries[1].count, 3);
        assert_eq!(entries[2].name, "scrap-wall");
        assert_eq!(entries[2].count, 9);
    }
}
