# mindustry-msav-parser

Standalone Rust CLI for inspecting Mindustry `.msav` map/save files without opening
Mindustry.

It mirrors the relevant save I/O structure from Mindustry:

- zlib-inflated `MSAV` files
- big-endian save version
- chunked regions (`meta`, `content`, `patches`, `map`, `entities`, `markers`,
  `custom`)
- Java `DataInput.readUTF` / modified UTF-8 strings
- `StringMap` metadata
- content headers for block/item/unit/etc ID mapping
- map tile RLE for floors, ores, and blocks
- legacy short building chunks for save versions 1 through 9

The goal is research/audit visibility, not byte-perfect game loading. It does
not deserialize building internals, entities, rules JSON, or custom mod chunks;
it skips those safely enough to continue parsing map terrain and placed block
IDs.

## Usage

```bash
cargo run -- /path/to/map.msav
```

Multiple files are supported:

```bash
cargo run -- \
  ../jsongenesis-redux-fork/maps/atlas-citadel.msav \
  /tmp/exogenesis-repos/JSONGenesis-Redux/maps/SprawlingVoid.msav
```

JSON output:

```bash
cargo run -- --json /path/to/map.msav
```

Show more entries in the top floor/ore/block lists:

```bash
cargo run -- --top 50 /path/to/map.msav
```

Check a map's embedded content header against a mod checkout:

```bash
cargo run -- \
  --content-root ../jsongenesis-redux-fork \
  /path/to/map.msav
```

This reports content-header names that do not appear in the target mod's
`content/` tree. It is a compatibility aid, not a perfect Mindustry validator:
the tool does not currently ship a full vanilla content database, so some
vanilla map names can appear as unavailable. Mod-prefixed entries such as
`exogenesis-*` and `xguctt-*` are the important ones to inspect.

Rewrite content-header aliases into a new `.msav`:

```bash
cargo run -- /path/to/map.msav \
  --replace exogenesis-liquid-radoactive-water=exogenesis-liquid-radioactive-water \
  --replace exogenesis-drone-A=exogenesis-drone-a \
  --rewrite-out /tmp/fixed-map.msav
```

The rewrite mode only changes names in the `content` region. It does not edit
tile bytes, building entity payloads, rules JSON, waves, or custom chunks.
That makes it useful for simple rename compatibility, but not for converting a
map whose buildings require missing block logic.

## Notes

Mindustry source cloned for reference:

```text
/tmp/Mindustry
```

Exogenesis comparison repos were moved to:

```text
/tmp/exogenesis-repos
```
