#!/usr/bin/env python3
"""zst.py IN OUT: zstd (level 19) compress a file; needs `pip install zstandard`."""
import sys

import zstandard

data = open(sys.argv[1], "rb").read()
open(sys.argv[2], "wb").write(zstandard.ZstdCompressor(level=19).compress(data))
