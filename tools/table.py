#!/usr/bin/env python3
"""table.py calcite_v1.h [NAME...]: writes src/table.rs, the places of the host functions this plugin uses."""
import re, sys
from pathlib import Path
R = Path(__file__).resolve().parent.parent; h = Path(sys.argv[1]).read_text()
b = h[h.index('typedef struct CalciteHostV1 {'):]; names = re.findall(r'\(\*([a-z_0-9]+)\)', b[:b.index('} CalciteHostV1;')])
old = (R/'src/table.rs').read_text(); want = [n.lower() for n in re.findall(r'pub const ([A-Z_0-9]+):', old)]+sys.argv[2:]
(R/'src/table.rs').write_text(old.split('\n')[0]+'\n\n'+''.join(f'pub const {w.upper()}: usize = {names.index(w)};\n' for w in dict.fromkeys(want)))
