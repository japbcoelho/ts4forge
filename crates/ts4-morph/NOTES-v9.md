# DMAP version 9 (game 1.124)

Status (2026-12-08): solved in ts4forge; TS4SimRipper still falls back to its bundled maps.

- Header: three extra bytes after shapeOrNormals; the first is the vector size (04 = packed u32
  X11:Y11:Z10, X in the low bits; 03 = RGB8). Every scan line is size-prefixed; raw rows are
  `width * vector_bytes` (x2 with a robe channel). Reader: `src/dmap.rs`.
- Some v9 maps store twice the horizontal resolution (ymBody_Female 27FE2BD7D11FDE65: 640x640, its v7
  copy 320x640). Sampling by relative position (`|u| * map_width`) handles it.
- Checks (`tests/real_dmap.rs`): `corpus_dmap` decodes all 1,560 DMAPs of the installation (0 failures);
  `v9_maps_match_older_copies` compares each v9 map with its older copy at the same relative position:
  mean difference 14-17 % of the mean value for shapes, 39-40 % for normals (the game changed these maps
  between versions; a wrong decode gives over 100 %). Only 18 game maps are v9.
- Visual check: a test spec with physique Heavy = 1 and Fit = 1 exports clean (RTX previews, 2026-12-08).
