<p><img src="docs/img/logo.png" alt="Antimatter logo" width="96" height="96"></p>

# Antimatter Server

A plugin for [Calcite](https://calcitemc.com) servers. Players who use [Antimatter](https://antimatter.rip) see all the way to the horizon, even
where nobody has been yet. Weaker PCs can load fewer real chunks and get more FPS. Players without Antimatter notice nothing.

![Land up to the horizon, far beyond the chunks around the player](docs/img/land.webp)

## Install

1. [Download the plugin](https://antimatter.rip/downloads#server) and put it into the `plugins` folder.
2. Restart the server.

**Server:** Calcite 1.0.2 or newer, Minecraft 26.4.1.<br>
**Players:** Antimatter 0.5.9 or newer, with Distant Land switched on in Video Settings.

## Good to know

- Bases stay private: players only see far away builds in places they have been to.
- It never generates or loads chunks, and uses one processor core at most.
- With the default settings, somebody with a lot of effort can learn something about the seed.
- Settings are in `plugins/antimatter-server/config.toml`. `/antimatter status` shows what the plugin is doing.

## Build

Needs Rust, zig and `cargo-zigbuild`. The packets are described in [docs/PROTOCOL.md](docs/PROTOCOL.md).

```
cargo test
./pack.sh linux-x64
calcite --pack-plugin package
```

## License

[PolyForm Shield 1.0.0](LICENSE.md): use, change and share it for anything except a competing product. Libraries: [THIRD_PARTY.txt](THIRD_PARTY.txt).

Required Notice: Copyright 2026 vancevoj (https://antimatter.rip)

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
