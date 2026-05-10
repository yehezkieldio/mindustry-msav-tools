# mindustry-msav-tools

Standalone Rust CLI for inspecting and lightly repairing Mindustry `.msav`
map/save files without launching the game.

`mindustry-msav-tools` opens zlib-compressed `MSAV` files, walks the chunked save
regions, reads metadata and content headers, parses map terrain/block placement
summaries, and can compare embedded content names against a Mindustry or mod
checkout. It is meant for research, compatibility audits, and small content-name
repair passes where opening the map in-game is slow or impossible.

The tool follows Mindustry's save I/O shape closely where that matters for
inspection:

- `MSAV` header validation and zlib inflation
- big-endian save version and chunk lengths
- save-version-dependent region order
- Java `DataInput.readUTF` / `DataOutput.writeUTF` modified UTF-8 strings
- `StringMap` metadata
- content header sections for item, block, liquid, unit, weather, team, and other
  Mindustry content types
- floor/ore RLE and block placement passes in map regions
- legacy short building chunks for save versions 1 through 9

It is not a full Mindustry loader. Building internals, entities, rule JSON, wave
data, custom mod chunks, and most game-specific validation are skipped or
reported only as structural warnings. The goal is useful visibility and targeted
content-header rewriting, not byte-perfect simulation.

## Features

- **Map and Save Inspection**: Reads one or more `.msav` files and reports
  compressed size, inflated size, save version, detected regions, selected
  metadata, content header counts, and parsed map dimensions.
- **Tile Content Summaries**: Counts the most common floors, ores, and placed
  blocks in the parsed map region, resolving IDs through the embedded content
  header when names are available.
- **Compatibility Checks**: Compares embedded content names against a target
  Mindustry or mod checkout's `content/` tree and reports missing mod-scoped
  names. Unprefixed names are treated as likely vanilla content because this
  crate does not bundle a vanilla content database.
- **Machine-Readable Output**: Emits the full report as pretty JSON for scripts,
  audits, and regression snapshots.
- **Content Header Rewriting**: Rewrites selected names in the `content` region
  and writes a new compressed `.msav`. This is useful for simple rename repairs
  where the map only needs header aliases updated.

## Pipeline

Each inspected file goes through a fixed sequence:

1. **Inflate**: The input bytes are zlib-inflated, then checked for the `MSAV`
   header and big-endian save version.
2. **Scan Regions**: The file is split into length-prefixed chunks. Region
   labels are inferred from the save version because Mindustry stores chunks in a
   fixed order rather than serializing diagnostic region names.
3. **Read Metadata**: The first region is parsed as a Mindustry `StringMap` when
   present, exposing fields such as map name, author, description, dimensions,
   and planet.
4. **Read Content Header**: The content region is decoded into content-type
   sections. These names provide ID lookup for map tile summaries and are the
   only bytes changed by rewrite mode.
5. **Check Compatibility**: When `--content-root` is provided, the target
   checkout's `content/**/*.json` and `content/**/*.hjson` files are loaded and
   compared with the embedded content names.
6. **Parse Map Region**: The expected map region is tried first, with fallback
   scanning over later chunks. The parser reads dimensions, floor/ore RLE,
   block placement, data flags, and skips building payload chunks.
7. **Report**: Text output is printed by default. `--json` emits the same data as
   pretty JSON.

Rewrite mode uses the same reader, replaces only selected content-header names,
then re-encodes the region list into a new zlib-compressed `MSAV` file.

## Building from Source

### Prerequisites

- [Rust](https://rustup.rs/) stable toolchain with edition 2024 support
- [`just`](https://github.com/casey/just) for development quality gates

### Build

```sh
git clone https://github.com/yehezkieldio/mindustry-msav-tools.git
cd mindustry-msav-tools
cargo build --release
```

The binary is placed at `./target/release/mindustry-msav-tools`.

To install from this checkout:

```sh
cargo install --path .
```

## Usage

Inspect one map or save file:

```sh
cargo run -- /path/to/map.msav
```

Inspect multiple files in one invocation:

```sh
cargo run -- \
  ../SomeMindustryMod/maps/atlas-citadel.msav \
  /tmp/maps/SprawlingVoid.msav
```

Emit JSON instead of the text report:

```sh
cargo run -- --json /path/to/map.msav
```

Show more entries in the top floor, ore, and block lists:

```sh
cargo run -- --top 50 /path/to/map.msav
```

Compare embedded content names against a Mindustry or mod checkout:

```sh
cargo run -- \
  --content-root ../SomeMindustryMod \
  /path/to/map.msav
```

`--content-root` expects a checkout with a `content/` directory. The scanner
loads `.json` and `.hjson` files, records their file stems, and also accepts the
`exogenesis-` prefix for matching Exogenesis-style content names. Names prefixed
with `exogenesis-` and `xguctt-` are treated as mod-scoped compatibility signals.

Rewrite content-header aliases into a new `.msav`:

```sh
cargo run -- /path/to/map.msav \
  --replace exogenesis-liquid-radoactive-water=exogenesis-liquid-radioactive-water \
  --replace exogenesis-drone-A=exogenesis-drone-a \
  --rewrite-out /tmp/fixed-map.msav
```

Rewrite mode requires exactly one input file and at least one `--replace OLD=NEW`
pair. It writes a new file and leaves the input untouched.

## Rewrite Scope

Content-header rewriting is intentionally narrow. It only changes names in the
`content` region and preserves the original section order. It does not edit map
tile bytes, building payloads, entity payloads, rules JSON, waves, or custom mod
chunks.

That means rewrite mode is appropriate for simple header rename compatibility:
for example, fixing a misspelled content name or aligning case after a mod rename.
It is not a converter for maps whose placed blocks require missing game logic,
changed building data, or broader mod migration.

## Output Notes

The text report includes:

- file path, save version, compressed bytes, and inflated bytes
- inferred region labels with offsets and lengths
- selected metadata fields when present
- content header type counts
- compatibility gaps when `--content-root` is provided
- map dimensions, tile count, building chunk count, data tile count, and top
  floor/ore/block entries
- warnings from non-fatal parse attempts

The JSON report exposes the same data through serializable structs from the
library crate. This is the better output format for tooling that needs stable
field names instead of human-oriented formatting.

## Development

The crate is intentionally small and split by data boundary:

- `src/main.rs`: CLI argument parsing and command dispatch
- `src/msav.rs`: compressed file I/O, region scanning, and content-header rewrite
  encoding
- `src/binary.rs`: big-endian primitives, chunk readers, and Java modified UTF-8
- `src/content.rs`: Mindustry content-header decoding and encoding
- `src/map.rs`: map region detection, terrain/block parsing, and count summaries
- `src/compatibility.rs`: `content/` tree scanning and embedded-name comparison
- `src/analysis.rs`: report assembly
- `src/report.rs`: text rendering

Quality gates:

```sh
just fmt
just check
just clippy
```

`just clippy` runs all targets and features with `-D warnings`.

## Reference Notes

The implementation was written against Mindustry's save-file layout and keeps
version-sensitive behavior explicit in code. When the game changes its save
format, update the parser from the live Mindustry source and add focused tests
for the affected region order, chunk encoding, or map pass before broadening the
reader.

## License

Licensed under the [MIT License](LICENSE).
