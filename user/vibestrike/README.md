# Vibe Strike

Select **Games → Vibe Strike**. Tab starts a fresh round on the other map.
After clearing a map, Enter advances and R replays it. F11 toggles fullscreen,
M toggles music and Escape returns to the desktop.

The circular minimap turns with the player. The amber panels show health,
elapsed round time and the current loadout. Orange dots count remaining
mutants. Keys 1 and 2 switch between the two fictional loadouts.

## 01 · Red Gorge

![Red Gorge in the ARM64 guest](../../docs/screenshots/vibestrike-red-gorge.png)

A narrow sunlit cut through sandstone opens into a depot with a long
southern bypass. The opening corridor leads to two different courtyards.

## 02 · Block 17

![Block 17 in the ARM64 guest](../../docs/screenshots/vibestrike-block-17.png)

An apartment district at dusk. A service lane connects the central court
to a loop of garages and residential buildings.

## Adding a level

Extend LEVELS in src/levels.rs and update its array length. Each level has
a title, a visual theme, rectangular rows and a slice of closed patrol
routes. Each route spawns one mutant. Use dots for open ground, # for
full-height walls and H for lower industrial structures. Keep the starting
cell at (1.8, 3.5) clear. Use axis-aligned segments including the last
waypoint back to the first. Run the standalone host test from the repository
root to check for disconnected routes and wall crossings.

```sh
rustc --edition 2024 --test user/vibestrike/tests/levels.rs -o /tmp/vibe-levels
/tmp/vibe-levels
cargo xtask build --release
python3 xtask/tests/vibe_strike_maps.py aarch64
python3 xtask/tests/vibe_strike.py aarch64
python3 xtask/tests/vibe_strike_round.py aarch64
python3 xtask/tests/vibe_strike_music.py aarch64
```

The shared game loop and grid traversal live in yarix_sdk::game. The
renderer draws one surface per ray and a textured floor. Height changes
affect silhouettes. Walkable upper floors and stacked rooms would need
additional geometry and collision support. The per-frame column storage
scales with viewport width. The depth-sorted actor list reuses its allocation.

The original generated atlas in src/atlas.rgb565 is a 768×768 little-endian
RGB565 image with three rows of 256×256 tiles. The first two rows contain
wall, floor and industrial or entrance textures per theme. The last row
holds three green-screen sprite poses. The game expands them once on startup.

## First-person artwork

The [FreeCS HUD](https://github.com/parhelia512/FreeCS/blob/master/Source/Client/HUD.c)
inspired the separate status displays. The artwork and implementation here
are original. The 512 KiB hands.rgb565 sheet holds two stacked 512×256
green-screen poses. The HUD decodes them once and uses the existing
nearest-neighbour blitter for presentation. Motion is sprite-based.
