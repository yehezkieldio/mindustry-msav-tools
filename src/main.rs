use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::Serialize;

const HEADER: &[u8; 4] = b"MSAV";
const CONTENT_TYPES: [&str; 18] = [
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

#[derive(Parser, Debug)]
#[command(about = "Inspect Mindustry .msav map/save files without launching the game.")]
struct Args {
    #[arg(required = true)]
    files: Vec<PathBuf>,

    #[arg(
        long,
        help = "Compare map content names against a Mindustry/mod content directory."
    )]
    content_root: Option<PathBuf>,

    #[arg(long, help = "Emit machine-readable JSON instead of text.")]
    json: bool,

    #[arg(
        long = "replace",
        value_name = "OLD=NEW",
        help = "Rewrite a content-header name. Use with --rewrite-out."
    )]
    replacements: Vec<String>,

    #[arg(
        long,
        value_name = "PATH",
        help = "Write a repaired .msav with content-header replacements applied. Requires one input file."
    )]
    rewrite_out: Option<PathBuf>,

    #[arg(
        long,
        default_value_t = 20,
        help = "Number of top tile/content entries to show."
    )]
    top: usize,
}

#[derive(Debug, Serialize)]
struct MsavReport {
    path: String,
    compressed_bytes: usize,
    inflated_bytes: usize,
    version: i32,
    regions: Vec<RegionReport>,
    meta: BTreeMap<String, String>,
    content: ContentReport,
    compatibility: Option<CompatibilityReport>,
    map: Option<MapReport>,
    warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
struct RegionReport {
    label: String,
    offset: usize,
    length: usize,
}

#[derive(Debug, Default, Serialize)]
struct ContentReport {
    mapped_types: usize,
    types: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Serialize)]
struct CompatibilityReport {
    content_root: String,
    available_content: usize,
    missing: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Serialize)]
struct MapReport {
    region_label: String,
    width: u16,
    height: u16,
    tiles: usize,
    floors: Vec<CountEntry>,
    ores: Vec<CountEntry>,
    blocks: Vec<CountEntry>,
    building_chunks: usize,
    non_building_entity_chunks: usize,
    data_tiles: usize,
    parsed_bytes: usize,
}

#[derive(Debug, Serialize)]
struct CountEntry {
    id: i16,
    name: String,
    count: usize,
}

#[derive(Clone)]
struct Region {
    label: String,
    offset: usize,
    data: Vec<u8>,
}

struct ParsedMsav {
    compressed_bytes: usize,
    inflated_bytes: usize,
    version: i32,
    regions: Vec<Region>,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn position(&self) -> usize {
        self.pos
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        if self.remaining() < len {
            bail!("unexpected EOF at byte {}, wanted {len} bytes", self.pos);
        }
        let start = self.pos;
        self.pos += len;
        Ok(&self.data[start..self.pos])
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn utf(&mut self) -> Result<String> {
        let len = self.u16()? as usize;
        let bytes = self.take(len)?;
        decode_modified_utf8(bytes)
    }

    fn chunk(&mut self) -> Result<(usize, &'a [u8])> {
        let length = self.i32()?;
        if length < 0 {
            bail!("negative chunk length {length}");
        }
        let start = self.pos;
        let data = self.take(length as usize)?;
        Ok((start, data))
    }

    fn skip_chunk(&mut self) -> Result<usize> {
        let length = self.i32()?;
        if length < 0 {
            bail!("negative chunk length {length}");
        }
        self.take(length as usize)?;
        Ok(length as usize)
    }

    fn skip_legacy_short_chunk(&mut self) -> Result<usize> {
        let length = self.u16()? as usize;
        self.take(length)?;
        Ok(length)
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let replacements = parse_replacements(&args.replacements)?;

    if let Some(out) = &args.rewrite_out {
        if args.files.len() != 1 {
            bail!("--rewrite-out requires exactly one input file");
        }
        if replacements.is_empty() {
            bail!("--rewrite-out requires at least one --replace OLD=NEW");
        }
        rewrite_file(&args.files[0], out, &replacements)?;
        println!("wrote {}", out.display());
        return Ok(());
    }

    let available_content = args
        .content_root
        .as_deref()
        .map(load_content_names)
        .transpose()?;
    let mut reports = Vec::new();

    for path in &args.files {
        reports.push(
            parse_file(
                path,
                args.content_root.as_deref(),
                available_content.as_ref(),
            )
            .with_context(|| format!("parsing {}", path.display()))?,
        );
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&reports)?);
    } else {
        for (index, report) in reports.iter().enumerate() {
            if index > 0 {
                println!();
            }
            print_report(report, args.top);
        }
    }

    Ok(())
}

fn parse_file(
    path: &Path,
    content_root: Option<&Path>,
    available_content: Option<&BTreeSet<String>>,
) -> Result<MsavReport> {
    let parsed = read_msav(path)?;
    let mut warnings = Vec::new();
    let meta = parsed
        .regions
        .first()
        .map(|region| read_string_map(&region.data))
        .transpose()?
        .unwrap_or_default();

    let mut content = ContentReport::default();
    if let Some(region) = parsed.regions.get(1) {
        match read_content_header(&region.data) {
            Ok(parsed) => content = parsed,
            Err(err) => warnings.push(format!("content header: {err:#}")),
        }
    }

    let compatibility = match (content_root, available_content) {
        (Some(root), Some(names)) => Some(check_compatibility(root, names, &content)),
        _ => None,
    };

    let map = find_map_region(parsed.version, &parsed.regions, &content, &mut warnings);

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
                length: region.data.len(),
            })
            .collect(),
        meta,
        content,
        compatibility,
        map,
        warnings,
    })
}

fn read_msav(path: &Path) -> Result<ParsedMsav> {
    let compressed = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut decoder = ZlibDecoder::new(&compressed[..]);
    let mut inflated = Vec::new();
    decoder
        .read_to_end(&mut inflated)
        .with_context(|| format!("inflating {}", path.display()))?;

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
    })
}

fn read_regions(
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
            data: data.to_vec(),
        });
    }

    let mut extra = 0usize;
    while input.remaining() >= 4 {
        let (offset, data) = input.chunk()?;
        regions.push(Region {
            label: format!("extra_{extra}"),
            offset: offset - 4,
            data: data.to_vec(),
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

fn expected_region_names(version: i32) -> Vec<&'static str> {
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

fn read_string_map(data: &[u8]) -> Result<BTreeMap<String, String>> {
    let mut input = Reader::new(data);
    let size = input.u16()? as usize;
    let mut map = BTreeMap::new();
    for _ in 0..size {
        map.insert(input.utf()?, input.utf()?);
    }
    Ok(map)
}

fn read_content_header(data: &[u8]) -> Result<ContentReport> {
    let mut input = Reader::new(data);
    let mapped = input.u8()? as usize;
    let mut report = ContentReport {
        mapped_types: mapped,
        types: BTreeMap::new(),
    };

    for _ in 0..mapped {
        let type_id = input.u8()? as usize;
        let type_name = CONTENT_TYPES
            .get(type_id)
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| format!("content_type_{type_id}"));
        let total = input.u16()? as usize;
        let mut names = Vec::with_capacity(total);
        for _ in 0..total {
            names.push(input.utf()?);
        }
        report.types.insert(type_name, names);
    }

    Ok(report)
}

fn write_content_header(
    report: &ContentReport,
    replacements: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.push(
        report
            .mapped_types
            .try_into()
            .context("too many mapped content types")?,
    );

    for (type_name, names) in &report.types {
        let type_id = CONTENT_TYPES
            .iter()
            .position(|value| value == type_name)
            .ok_or_else(|| anyhow!("unknown content type {type_name}"))?;
        out.push(type_id.try_into().context("content type id overflow")?);
        write_u16(
            &mut out,
            names
                .len()
                .try_into()
                .context("too many names in content type")?,
        );
        for name in names {
            let rewritten = replacements.get(name).unwrap_or(name);
            write_utf(&mut out, rewritten)?;
        }
    }

    Ok(out)
}

fn parse_replacements(values: &[String]) -> Result<HashMap<String, String>> {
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

fn rewrite_file(
    input_path: &Path,
    output_path: &Path,
    replacements: &HashMap<String, String>,
) -> Result<()> {
    let mut parsed = read_msav(input_path)?;
    let content_region = parsed
        .regions
        .get_mut(1)
        .ok_or_else(|| anyhow!("missing content region"))?;
    let content = read_content_header(&content_region.data)?;
    let rewritten = write_content_header(&content, replacements)?;
    content_region.data = rewritten;

    let mut inflated = Vec::new();
    inflated.extend_from_slice(HEADER);
    write_i32(&mut inflated, parsed.version);
    for region in &parsed.regions {
        write_i32(
            &mut inflated,
            region.data.len().try_into().context("region too large")?,
        );
        inflated.extend_from_slice(&region.data);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&inflated)?;
    let compressed = encoder.finish()?;
    fs::write(output_path, compressed).with_context(|| format!("writing {}", output_path.display()))
}

fn load_content_names(root: &Path) -> Result<BTreeSet<String>> {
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

fn check_compatibility(
    root: &Path,
    available_content: &BTreeSet<String>,
    content: &ContentReport,
) -> CompatibilityReport {
    let mut missing = BTreeMap::new();
    for (type_name, names) in &content.types {
        let unresolved: Vec<_> = names
            .iter()
            .filter(|name| !is_known_content_name(name, available_content))
            .cloned()
            .collect();
        if !unresolved.is_empty() {
            missing.insert(type_name.clone(), unresolved);
        }
    }

    CompatibilityReport {
        content_root: root.display().to_string(),
        available_content: available_content.len(),
        missing,
    }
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
    // Non-prefixed names may be vanilla Mindustry content. The parser does not ship
    // a full vanilla content database, so only prefixed/mod-looking names are treated
    // as compatibility failures here.
    !name.contains('-')
}

fn find_map_region(
    version: i32,
    regions: &[Region],
    content: &ContentReport,
    warnings: &mut Vec<String>,
) -> Option<MapReport> {
    for region in regions.iter().skip(2) {
        if region.data.len() < 4 {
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

fn parse_map_region(version: i32, region: &Region, content: &ContentReport) -> Result<MapReport> {
    let mut input = Reader::new(&region.data);
    let width = input.u16()?;
    let height = input.u16()?;
    let tiles = width as usize * height as usize;
    if width == 0 || height == 0 || tiles > 2_000_000 {
        bail!("implausible dimensions {width}x{height}");
    }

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

    let mut blocks = BTreeMap::<i16, usize>::new();
    let mut building_chunks = 0usize;
    let mut non_building_entity_chunks = 0usize;
    let mut data_tiles = 0usize;
    let mut consumed = 0usize;
    while consumed < tiles {
        let block = input.i16()?;
        let packed = input.u8()?;
        let had_entity = packed & 1 != 0;
        let had_data_old = packed & 2 != 0;
        let had_data_new = packed & 4 != 0;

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
                if version <= 9 {
                    input.skip_legacy_short_chunk()?;
                } else {
                    input.skip_chunk()?;
                }
                building_chunks += 1;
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

        if had_entity && !is_center {
            non_building_entity_chunks += 1;
        }
    }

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

fn top_counts(
    counts: BTreeMap<i16, usize>,
    content: &ContentReport,
    content_type: &str,
) -> Vec<CountEntry> {
    let names = content.types.get(content_type);
    let mut entries: Vec<_> = counts
        .into_iter()
        .map(|(id, count)| CountEntry {
            id,
            name: names
                .and_then(|values| values.get(id as usize))
                .cloned()
                .unwrap_or_else(|| format!("#{id}")),
            count,
        })
        .collect();
    entries.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    entries
}

fn print_report(report: &MsavReport, top: usize) {
    println!("{}", report.path);
    println!(
        "  version {} | {} compressed bytes | {} inflated bytes",
        report.version, report.compressed_bytes, report.inflated_bytes
    );

    if !report.meta.is_empty() {
        let wanted = [
            "name",
            "mapname",
            "author",
            "description",
            "width",
            "height",
            "planet",
        ];
        let rendered: Vec<_> = wanted
            .iter()
            .filter_map(|key| {
                report
                    .meta
                    .get(*key)
                    .map(|value| format!("{key}={value:?}"))
            })
            .collect();
        if !rendered.is_empty() {
            println!("  meta: {}", rendered.join(", "));
        }
    }

    println!("  regions:");
    for region in &report.regions {
        println!(
            "    {:>8}  offset {:>8}  length {:>8}",
            region.label, region.offset, region.length
        );
    }

    if !report.content.types.is_empty() {
        println!("  content header:");
        for (type_name, names) in &report.content.types {
            println!("    {type_name}: {}", names.len());
        }
    }

    if let Some(compatibility) = &report.compatibility {
        println!("  compatibility against {}:", compatibility.content_root);
        if compatibility.missing.is_empty() {
            println!("    no mod-prefixed content gaps detected");
        } else {
            for (type_name, names) in &compatibility.missing {
                println!("    {type_name}: {} unavailable/modded names", names.len());
                for name in names.iter().take(top) {
                    println!("      {name}");
                }
                if names.len() > top {
                    println!("      ... {} more", names.len() - top);
                }
            }
        }
    }

    if let Some(map) = &report.map {
        println!(
            "  map: {}x{} ({} tiles) from {} | building chunks {} | data tiles {}",
            map.width, map.height, map.tiles, map.region_label, map.building_chunks, map.data_tiles
        );
        print_counts("floors", &map.floors, top);
        print_counts("ores", &map.ores, top);
        print_counts("blocks", &map.blocks, top);
    } else {
        println!("  map: not parsed");
    }

    if !report.warnings.is_empty() {
        println!("  warnings:");
        for warning in &report.warnings {
            println!("    {warning}");
        }
    }
}

fn print_counts(label: &str, counts: &[CountEntry], top: usize) {
    println!("    {label}:");
    for entry in counts.iter().take(top) {
        println!("      {:>7}  {:<42} {}", entry.id, entry.name, entry.count);
    }
}

fn decode_modified_utf8(bytes: &[u8]) -> Result<String> {
    let mut units = Vec::<u16>::new();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b >> 7 == 0 {
            units.push(b as u16);
            i += 1;
        } else if (b & 0xE0) == 0xC0 {
            if i + 1 >= bytes.len() {
                bail!("truncated modified UTF-8 sequence");
            }
            let b2 = bytes[i + 1];
            if (b2 & 0xC0) != 0x80 {
                bail!("invalid modified UTF-8 continuation byte");
            }
            units.push((((b & 0x1F) as u16) << 6) | ((b2 & 0x3F) as u16));
            i += 2;
        } else if (b & 0xF0) == 0xE0 {
            if i + 2 >= bytes.len() {
                bail!("truncated modified UTF-8 sequence");
            }
            let b2 = bytes[i + 1];
            let b3 = bytes[i + 2];
            if (b2 & 0xC0) != 0x80 || (b3 & 0xC0) != 0x80 {
                bail!("invalid modified UTF-8 continuation byte");
            }
            units.push(
                (((b & 0x0F) as u16) << 12) | (((b2 & 0x3F) as u16) << 6) | ((b3 & 0x3F) as u16),
            );
            i += 3;
        } else {
            return Err(anyhow!("unsupported modified UTF-8 leading byte 0x{b:02x}"));
        }
    }

    String::from_utf16(&units).context("decoding UTF-16 units from modified UTF-8")
}

fn write_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn write_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn write_utf(out: &mut Vec<u8>, value: &str) -> Result<()> {
    let mut bytes = Vec::new();
    for unit in value.encode_utf16() {
        if unit != 0 && unit <= 0x7f {
            bytes.push(unit as u8);
        } else if unit <= 0x07ff {
            bytes.push((0xc0 | ((unit >> 6) & 0x1f)) as u8);
            bytes.push((0x80 | (unit & 0x3f)) as u8);
        } else {
            bytes.push((0xe0 | ((unit >> 12) & 0x0f)) as u8);
            bytes.push((0x80 | ((unit >> 6) & 0x3f)) as u8);
            bytes.push((0x80 | (unit & 0x3f)) as u8);
        }
    }
    let len: u16 = bytes
        .len()
        .try_into()
        .with_context(|| format!("string too long for DataOutput.writeUTF: {value}"))?;
    write_u16(out, len);
    out.extend_from_slice(&bytes);
    Ok(())
}
