<p><img src="docs/img/logo.png" alt="Antimatter logo" width="96" height="96"></p>

# Antimatter Server

A plugin for [Calcite](https://calcitemc.com) servers. Players who use [Antimatter](https://antimatter.rip) see the land far beyond the view
distance, even where nobody has been yet. Players without Antimatter notice nothing.

![Land up to the horizon, far beyond the chunks around the player](docs/img/land.webp)

## Download

Get `antimatter-server-0.1.0.calcite` from https://antimatter.rip/downloads

| | Needs |
|---|---|
| Server | Calcite 1.0.2 or newer, Minecraft 26.4.1 |
| Players | Antimatter 0.5.9 or newer, with Distant Land switched on in Video Settings |

Calcite 1.0.0 and 1.0.1 can crash with any plugin written in Rust or C. On those the plugin only says so in the log and does nothing.

## Install

1. Put `antimatter-server-0.1.0.calcite` into the folder `plugins`. Remove an older version first, with two of them Calcite loads the older one.
2. Restart the server.

`/antimatter status` shows what the plugin is doing. Only operators can use it.

## Settings

They are in `plugins/antimatter-server/config.toml`. Restart the server after a change.

| Setting | Default | What it does |
|---|---|---|
| `land` | `"all"` | which land players see: `"all"`, only `"generated"`, only `"computed"`, or `"off"` |
| `buildings` | `"visited"` | who sees from far away what players have built: `"visited"` only who has been there, `"all"` everybody |
| `distance` | `4096` | how far players see it, in blocks |
| `speed` | `512` | how many kilobytes a second one player gets at most |
| `cores` | `1.0` | how many processor cores it may use at most |

With `"all"` and `"computed"`, somebody with much effort can learn something about the seed.

Players do not see from far away what others have built. Where somebody has lived or built, everybody else sees the land as nature made it.
For a lobby or a creative server, `buildings = "all"` changes that.

## What it does to the server

The plugin has its own threads with low priority, and they keep to the limit in the settings. The server's own thread only hands over packets that
are ready. No chunk is ever generated or loaded for it: land that was generated is read from the saved world, the rest is computed from the
formulas of world generation.

The result is kept in `plugins-data/antimatter-server`. It takes about a fiftieth of the size of the world and can be deleted at any time.

## Build it yourself

You need Rust, [zig](https://ziglang.org) and `cargo-zigbuild`.

```
cargo test
./pack.sh linux-x64
calcite --pack-plugin package
```

`pack.sh` also takes `linux-arm64`, `windows-x64`, `macos-arm64` and `macos-x64`, several at once if you like.

## What is where

| | |
|---|---|
| `src/plugin.rs` | the border to Calcite |
| `src/engine.rs` | the threads that make land and answer players |
| `src/gen` | land nobody has been to, from the formulas and the seed |
| `src/region.rs`, `src/nbt.rs`, `src/view.rs` | land from the saved world |
| `examples` | small programs for looking at land and measuring without a game |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | the packets between server and client |
| [docs/MEASURED.md](docs/MEASURED.md) | which ideas were measured, and which were worth it |

## License

[PolyForm Shield 1.0.0](LICENSE.md). You can use, change and share this for anything except a product that competes with it. The license also
covers the 0.1.0 file on the website. Licenses of the libraries inside are in [THIRD_PARTY.txt](THIRD_PARTY.txt).

Required Notice: Copyright 2026 vancevoj (https://antimatter.rip)

NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
