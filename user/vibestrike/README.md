# Vibe Strike

Select **Games → Vibe Strike**. Click rows to cycle settings or use Up/Down
to select a row, Left/Right to change it and Enter to activate. The amber
square marks your starting position.

![Match setup](../../docs/screenshots/vibestrike-setup.png)

- **Elimination** gives you one life to clear every patrol.
- **Deathmatch** is a solo race against the combined bot team. First to 10
  wins. Bots return after three seconds. You respawn immediately at the
  entrance with full health and supplies.
- **Free exploration** has no enemies or time limit.

Press **P** or **Escape** to pause and release the pointer. Resume keeps the
current map and mode. **Start new match** applies a new map or mode. **Quit**
closes the game. After a win Enter advances and R replays. Tab changes maps
during play. F11 toggles fullscreen, M toggles music and F in the menu
switches the frame limit. Move with WASD, look with the mouse, click to
fire and press R to reload. Hold Ctrl or C to crouch and walk more slowly.
Hold the right mouse button for a smooth 1.5× zoom with reduced look sensitivity.

Render scale changes the world resolution while keeping the HUD at native
size. Try 50% and 30 FPS under software emulation. Performance shows the
average FPS and milliseconds per frame over at least half a second.
Each launch selects Deathmatch. Map, graphics and audio choices are saved on a worker in `/data/vibestrike.cfg` when writable.

With a VirtIO evdev gamepad, the left stick or D-pad navigates, moves and
turns. South confirms, East acts as Escape, Start opens the menu, shoulder
buttons strafe and the right trigger button fires. This requires digital
trigger events. Analog trigger axes and native USB pads are unsupported.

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

## 03 · Freight Hall

![Freight Hall Deathmatch](../../docs/screenshots/vibestrike-deathmatch.png)

Cross the outdoor freight yard to enter the covered loading hall. Six
patrols cover the connecting lanes and the south loop.

## Adding a level

Extend LEVELS in src/levels.rs and update its array length and the MAPS list in src/menu.rs. Each level has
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
python3 xtask/tests/vibe_strike_modes.py aarch64
python3 xtask/tests/vibe_strike_camera.py aarch64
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

The HUD uses separate status displays and original artwork.
The 512 KiB hands.rgb565 sheet holds two stacked 512×256
green-screen poses. The HUD decodes them once and uses the existing
nearest-neighbour blitter for presentation. Motion is sprite-based.
