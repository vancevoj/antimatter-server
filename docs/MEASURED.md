# What was measured, and what came of it

The aim is what players with Antimatter feel: more frames, less stutter, faster arrival. Every idea was measured with a real client first. Numbers are
percentages against the same client in the same place without the idea. "Weak" is a small integrated graphics chip with four processor threads and
2 GB for the game.

## Kept

| Idea | Result |
|---|---|
| Fewer real chunks when land from the server lies behind them (the client asks for them itself, `land.near`) | Weak, in flight, 12 instead of 24 chunks, changed every 40 seconds within one session: 33 % more frames, the slowest hundredth of the frames 27 % shorter, 55 % less time lost in hitches, 27 % less processor time. The picture is nearly the same. On a strong card it does not pay, so it only happens when the computer does not reach what the display can show, or stutters, and it is taken back when it does not help. The game sends other players only as far as chunks are asked for, so the server says how many it takes to see everybody who would be in sight, and the client asks for no fewer: with two clients on a server with 24 chunks the slow one saw the other at 14, 18, 20, 22 and 23 chunks just as the fast one did |
| Looking for the player's place five times a second, and letting a question wait for it | After a teleport the first land is there after 0.25 s instead of 1.5 s (median of twelve jumps) |
| Asking again when a question got lost and the player stands still | Before, the land could stay away until the player moved |
| Keeping computed land for the next player who asks | A hundred players who arrive together at one place have all their land after 2.7 s instead of 43.6 s |

## Not built

| Idea | Why not |
|---|---|
| Not sending mobs behind walls | 400 mobs behind stone changed the time of a frame by 2 %, less than from one try to the next. Antimatter does not draw them anyway |
| Fewer or bundled packets for mobs, items, armour stands and signs | In the middle of 963 of them all packets together are 0.6 % of the work of the render thread. Nothing that saves packets can save more than that. The time goes into drawing what the player sees |
| Another order or pace of the chunks | Calcite sends chunks itself and lets no plugin reorder or hold them back. The client already tells the server how many it can take |
| Not sending chunks again to somebody who comes back | The game's client forgets chunks that are out of range, and the server cannot know what an older one still has. The land covers the gap |
| Capes for players without Antimatter | The game takes a player's cape only from the profile, signed by Mojang |

## What it costs

| | |
|---|---|
| The server | About 1 % of a processor core with two players in flight. Two servers at the same time with the same flight, one with the plugin and one without: the longest tick of a minute was 96 ms with it and 104 ms without it in the mean of twelve minutes |
| The network | About 0.5 to 3 MB for a player's first arrival, nothing for land they have already |
| The disk | About a fiftieth of the size of the world |
| The client | Drawing the land: 2.5 to 17 % of the frames on the weak chip, depending on the view, a quarter of a millisecond a frame on a strong card |
