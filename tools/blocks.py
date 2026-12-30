#!/usr/bin/env python3
"""blocks.py GAME.jar: writes src/small.txt, the blocks of the game that are not ground: grass, flowers, torches. From the game's own list for its height maps."""
import json, sys, zipfile
from pathlib import Path
z = zipfile.ZipFile(sys.argv[1]); D = 'data/minecraft/'
def tag(n):
    out = set()
    for v in json.loads(z.read(f'{D}tags/block/{n}.json'))['values']:
        v = v if isinstance(v, str) else v['id']; out |= tag(v[1:].removeprefix('minecraft:')) if v[0] == '#' else {v.removeprefix('minecraft:')}
    return out
every = {n.split('/')[-1][:-5] for n in z.namelist() if n.startswith('assets/minecraft/blockstates/')}
small = sorted(every-tag('blocks_motion_in_heightmap')-{'air', 'cave_air', 'void_air', 'water', 'kelp', 'kelp_plant', 'seagrass', 'tall_seagrass', 'bubble_column', 'snow', 'lava'})
(Path(__file__).resolve().parent.parent/'src/small.txt').write_text('\n'.join(small)+'\n'); print(len(every), 'blocks,', len(small), 'small:', *small[:400:9])
