use std::{collections::HashMap, fs, io::Read, io::Write, ops::Range, path::Path};

use anyhow::{Context, Result, anyhow, bail};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

use crate::{
    binary::{Reader, write_i32},
    content::{read_content_header, write_content_header},
};

const HEADER: &[u8; 4] = b"MSAV";

#[derive(Clone)]
pub struct Region {
    pub label: String,
    pub offset: usize,
    data: Range<usize>,
}

#[derive(Clone, Copy)]
pub struct RegionView<'a> {
    pub label: &'a str,
    pub offset: usize,
    pub data: &'a [u8],
}

pub struct ParsedMsav {
    pub compressed_bytes: usize,
    pub inflated_bytes: usize,
    pub version: i32,
    pub regions: Vec<Region>,
    inflated: Vec<u8>,
}

impl Region {
    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn view<'a>(&'a self, inflated: &'a [u8]) -> RegionView<'a> {
        RegionView {
            label: &self.label,
            offset: self.offset,
            data: &inflated[self.data.clone()],
        }
    }
}

impl ParsedMsav {
    pub fn region_data(&self, index: usize) -> Option<&[u8]> {
        self.regions
            .get(index)
            .map(|region| &self.inflated[region.data.clone()])
    }

    pub fn region_views(&self) -> Vec<RegionView<'_>> {
        self.regions
            .iter()
            .map(|region| region.view(&self.inflated))
            .collect()
    }
}

pub fn read_msav(path: &Path) -> Result<ParsedMsav> {
    let compressed = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let inflated =
        inflate_msav(&compressed).with_context(|| format!("inflating {}", path.display()))?;

    let mut input = Reader::new(&inflated);
    if input.take(4)? != HEADER {
        bail!("incorrect header, expected MSAV");
    }
    let version = input.i32()?;
    let mut warnings = Vec::new();
    let regions = read_regions(version, &mut input, &mut warnings)?;
    if !warnings.is_empty() {
        bail!("could not scan chunks: {}", warnings.join("; "));
    }

    Ok(ParsedMsav {
        compressed_bytes: compressed.len(),
        inflated_bytes: inflated.len(),
        version,
        regions,
        inflated,
    })
}

pub fn read_regions(
    version: i32,
    input: &mut Reader<'_>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Region>> {
    let names = expected_region_names(version);
    let mut regions = Vec::new();

    for name in names {
        if input.remaining() < 4 {
            break;
        }
        let (offset, data) = input.chunk()?;
        regions.push(Region {
            label: name.to_string(),
            offset: offset - 4,
            data: offset..offset + data.len(),
        });
    }

    let mut extra = 0usize;
    while input.remaining() >= 4 {
        let (offset, data) = input.chunk()?;
        regions.push(Region {
            label: format!("extra_{extra}"),
            offset: offset - 4,
            data: offset..offset + data.len(),
        });
        extra += 1;
    }

    if input.remaining() != 0 {
        warnings.push(format!(
            "{} trailing bytes after chunk scan",
            input.remaining()
        ));
    }

    Ok(regions)
}

pub fn rewrite_content_header_file(
    input_path: &Path,
    output_path: &Path,
    replacements: &HashMap<String, String>,
) -> Result<()> {
    let parsed = read_msav(input_path)?;
    let content_region = parsed
        .region_data(1)
        .ok_or_else(|| anyhow!("missing content region"))?;
    let content = read_content_header(content_region)?;
    let rewritten_content = write_content_header(&content, replacements)?;

    let compressed = encode_msav(&parsed, Some((1, rewritten_content.as_slice())))?;
    fs::write(output_path, compressed).with_context(|| format!("writing {}", output_path.display()))
}

pub fn expected_region_names(version: i32) -> Vec<&'static str> {
    // Mindustry's writeRegion/readRegion labels are Java-side diagnostics only.
    // The file stores chunks in this order without serializing the names.
    if version <= 6 {
        vec!["meta", "content", "map", "entities"]
    } else {
        let mut names = vec!["meta", "content"];
        if version >= 11 {
            names.push("patches");
        }
        names.push("map");
        names.push("entities");
        if version >= 8 {
            names.push("markers");
        }
        names.push("custom");
        names
    }
}

fn inflate_msav(compressed: &[u8]) -> Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(compressed);
    let mut inflated = Vec::new();
    decoder.read_to_end(&mut inflated)?;
    Ok(inflated)
}

fn encode_msav(parsed: &ParsedMsav, replacement: Option<(usize, &[u8])>) -> Result<Vec<u8>> {
    let mut inflated = Vec::new();
    inflated.extend_from_slice(HEADER);
    write_i32(&mut inflated, parsed.version);
    for (index, region) in parsed.regions.iter().enumerate() {
        let data = replacement
            .filter(|(replacement_index, _)| *replacement_index == index)
            .map(|(_, data)| data)
            .unwrap_or_else(|| &parsed.inflated[region.data.clone()]);
        write_i32(
            &mut inflated,
            data.len().try_into().context("region too large")?,
        );
        inflated.extend_from_slice(data);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&inflated)?;
    Ok(encoder.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_chunk(out: &mut Vec<u8>, data: &[u8]) -> Range<usize> {
        write_i32(out, data.len().try_into().unwrap());
        let start = out.len();
        out.extend_from_slice(data);
        start..out.len()
    }

    #[test]
    fn version_seven_regions_match_legacy_map_files() {
        assert_eq!(
            expected_region_names(7),
            ["meta", "content", "map", "entities", "custom"]
        );
    }

    #[test]
    fn modern_regions_include_patches_and_markers() {
        assert_eq!(
            expected_region_names(152),
            [
                "meta", "content", "patches", "map", "entities", "markers", "custom"
            ]
        );
    }

    #[test]
    fn region_views_borrow_from_inflated_msav_buffer() {
        let mut inflated = Vec::from(*HEADER);
        write_i32(&mut inflated, 7);
        push_chunk(&mut inflated, b"meta");
        push_chunk(&mut inflated, b"content");

        let mut input = Reader::new(&inflated);
        assert_eq!(input.take(4).unwrap(), HEADER);
        let version = input.i32().unwrap();
        let regions = read_regions(version, &mut input, &mut Vec::new()).unwrap();
        let parsed = ParsedMsav {
            compressed_bytes: 0,
            inflated_bytes: inflated.len(),
            version,
            regions,
            inflated,
        };

        let views = parsed.region_views();

        assert_eq!(views[0].label, "meta");
        assert_eq!(views[0].data, b"meta");
        assert_eq!(views[1].label, "content");
        assert_eq!(views[1].data, b"content");
    }

    #[test]
    fn encode_msav_replaces_only_requested_region() {
        let mut inflated = Vec::from(*HEADER);
        write_i32(&mut inflated, 7);
        let meta = push_chunk(&mut inflated, b"meta");
        let content = push_chunk(&mut inflated, b"old");
        let map = push_chunk(&mut inflated, b"map");
        let parsed = ParsedMsav {
            compressed_bytes: 0,
            inflated_bytes: inflated.len(),
            version: 7,
            regions: vec![
                Region {
                    label: "meta".to_string(),
                    offset: meta.start - 4,
                    data: meta,
                },
                Region {
                    label: "content".to_string(),
                    offset: content.start - 4,
                    data: content,
                },
                Region {
                    label: "map".to_string(),
                    offset: map.start - 4,
                    data: map,
                },
            ],
            inflated,
        };

        let compressed = encode_msav(&parsed, Some((1, b"new-content"))).unwrap();
        let inflated = inflate_msav(&compressed).unwrap();
        let mut input = Reader::new(&inflated);
        assert_eq!(input.take(4).unwrap(), HEADER);
        assert_eq!(input.i32().unwrap(), 7);
        assert_eq!(input.chunk().unwrap().1, b"meta");
        assert_eq!(input.chunk().unwrap().1, b"new-content");
        assert_eq!(input.chunk().unwrap().1, b"map");
        assert_eq!(input.remaining(), 0);
    }
}
