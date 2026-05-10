# mindustry-msav-tools

Standalone Rust CLI for inspecting and lightly repairing Mindustry `.msav`
map/save files without launching the game.

`mindustry-msav-tools` helps audit maps and saves from the terminal. It reports
basic file metadata, map dimensions, common floors/ores/blocks, embedded content
names, and compatibility gaps against a Mindustry or mod checkout. It can also
write a repaired copy of a map when the fix is just a content-name alias.

This is an inspection and repair utility, not a replacement for Mindustry's map
loader. It does not try to fully interpret buildings, entities, rules, waves, or
custom mod data.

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

## Building from Source

### Prerequisites

- [Rust](https://rustup.rs/) stable toolchain with edition 2024 support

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
uses `.json` and `.hjson` content files to decide which embedded names are
available. Unprefixed names are treated as likely vanilla content; mod-prefixed
names are the ones worth inspecting closely.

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
embedded content list. It does not edit map tiles, building payloads, entities,
rules, waves, or custom mod data.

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

## License

Licensed under the [MIT License](LICENSE).
