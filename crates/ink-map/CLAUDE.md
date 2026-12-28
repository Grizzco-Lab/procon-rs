# ink-map

Who holds the ink at any place of the stage, from the game's own paint map (11.3.0), which the emulator's texture socket hands over (`tools/emulator`).

- `Reader`, on a thread of its own, finds the map from guest memory and reads it about once a second, and the floors round a place more often (`focus`). Each surface is a `Chart` in world coordinates, so no file derived from the game is needed.
- `InkMap` is one reading: the floors as a grid of 0.5-unit cells without heights (ink under a bridge reads for the bridge too), each cell's word with its own frame (`owner_at`); `owner_on` answers for the stage's walls.
- A Fish Stick has no chart but a paint texture of its own (`ColumnInk`, `InkMap::columns`), read only while it stands: a texel for each eighth of a unit up, its four sides by way off its forward (`column_side`, `side_way`). `ColumnInk::side` says where a side's ink stops going up and where it goes on.
- Every reading has a number (`InkMap::n`) and can be kept in a file (`Writer`, `Journal::at`), so that a decision made on a map can be made again offline on the same one.

The bot's `PaintMap::owner` answers from it (`grizzco-bot play --ink <socket>`), and so does the Game map (`src/studio/ink_layer.rs`). Against what the feet read on a step onto a new cell it is right for our ink in 80% and for bare ground in 75%, and names two thirds of the enemy's cells before they are stepped on. Tested on Spawning Grounds at normal and high tide only.
