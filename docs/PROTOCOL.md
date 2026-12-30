# The channel `antimatter:land`, version 2

Land far beyond the view distance, from Antimatter Server to Antimatter clients. Play state only.

The server announces the channel in `minecraft:register`, as every Calcite plugin's channel is. A client that wants land announces it too and
says HELLO. Everything after that is an answer: a client that does not ask gets nothing.

Numbers: `varint` has 7 bits a byte, the lowest first, the highest bit says that there is more. `signed` is a varint of `v << 1 ^ v >> 31`.
`u8`, `u32` and `u64` are big endian. `text` is a varint length and UTF-8.

A **piece** has 32 by 32 columns. At level 0 a column is one block wide, at every further level twice as wide, up to level 10. Piece `x z` of a
level starts at block `x * 32 * 2^level`.

## Client to server

| Kind | Content |
|---|---|
| `1` HELLO | u8 version |
| `2` WANT | varint dimension, varint count, then for each: u8 level, signed x, signed z, u32 stamp of what the client has (0: nothing) |
| `3` STOP | nothing |

A new WANT replaces what the one before it asked for and did not get yet. At most 4096 pieces, and 32767 bytes, as for every payload. The first
one is answered first. There is no answer for pieces too far from the player and for other dimensions than the player's; ask again later.

## Server to client

| Kind | Content |
|---|---|
| `1` HELLO | u8 version, u64 number of the world, varint distance in blocks, varint count of dimensions, then for each: text name, signed lowest y, signed sea level |
| `2` NAMES | varint first number, varint count, then the names. Names of blocks and biomes, numbered in the order they come |
| `4` NEAR | varint chunks: the client must not ask the server for a smaller view distance than this |
| `3` PIECES | until the end: varint dimension, u8 level, signed x, signed z, u32 stamp, u8 parts, then for the parts `1` and `2` that are there: varint length and content |

The number of the world is random and belongs to one world on one server. Clients keep land under it. NAMES comes before the first piece that
uses them.

A client may ask the server for fewer chunks than its player has set, when it is slow and has the land instead. But the game sends other players only
as far as chunks are asked for. NEAR says how far that has to be at the moment so that everybody stays in sight who would be at the full distance: a
number in steps of four, with room to spare, sent whenever it changes. A client that was not told a number asks for everything the player has set.
Version 1 did not have NEAR (Antimatter 0.5.6 to 0.5.8) and gets no answer.

Parts: `1` columns, `2` grid, `4` the client's stamp is still right, `0` nothing is known. Columns are what was generated. The grid is computed
and says how the land will be where columns are unknown. A piece the client was given is sent again when it changes.

### Columns (raw deflate)

* u8 flags. `1`: there is light.
* 1024 kinds, x running fastest: `0` unknown, `1` ground, `2` water, `3` tree, `4` nothing at all (the End).
* For each column that is neither `0` nor `4`: signed height, as the difference to the one before it in its row, for the first in a row to the
  first of the row above. The height is the first y above it.
* For each water and tree: signed height minus the height of the ground below it.
* Blocks: varint count of different ones, their numbers as varints, and with more than one a varint index for each column. For trees the leaves,
  for water the bed (`minecraft:air`: too deep to say).
* Biomes, in the same way.
* With flag `1`: a byte for each column, the light of blocks on it.

### Grid (raw deflate)

* u8 power of two of the step in blocks, u8 count of places on a side. The first place is the corner of the piece, the last the corner of the
  next one.
* For each place: signed half of the height of the ground, as the difference to the one before. `-1024`: no ground.
* u8 count of biomes, their numbers as varints, then a byte for each place.

Water stands up to the sea level where the ground is lower.
