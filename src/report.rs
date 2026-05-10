use crate::{analysis::MsavReport, map::CountEntry};

pub fn print_report(report: &MsavReport, top: usize) {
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

    if !report.content.sections().is_empty() {
        println!("  content header:");
        for section in report.content.sections() {
            println!("    {}: {}", section.type_name(), section.names().len());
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
