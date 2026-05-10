use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::Parser;
use mindustry_msav_tools::{
    analysis::parse_file, compatibility::load_content_names, content::parse_replacements,
    msav::rewrite_content_header_file, report::print_report,
};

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
        rewrite_content_header_file(&args.files[0], out, &replacements)?;
        println!("wrote {}", out.display());
        return Ok(());
    }

    let available_content = args
        .content_root
        .as_deref()
        .map(load_content_names)
        .transpose()?;

    let mut reports = Vec::with_capacity(args.files.len());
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
