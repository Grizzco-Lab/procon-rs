# grizzco-bot

A hand-written Salmon Run bot in Rust. It plays the emulator from the game's state and the controller alone, and is also the offline world AgentZero's policy learns in. Depends on `gameplay-data` and `ink-map` only.

## How it decides

- `world` tracks what a row shows (the player, Salmonids with their velocities, eggs, attacks). `danger` is the forecast of the next seconds: zones that will be hit at a known time, and what chases the player.
- `goals` lists the kills to be had, each with its window, its shot and where its eggs come down.
- `decide::tree` is the search: short moves of the feet with a rule for the gun (`sequences`) are pushed one after the other by `judge` on a copy of the bot's own world model, the best of each slice of time going on to a common horizon. A run that dies on the way is worth little whatever it killed.
- `executor` drives the chosen sequence part by part and has it made again when the world leaves it. `planner` runs the search on threads of its own, ahead of the drive.
- Where no sequence is under way the reactive brain has the feet: `tactics` proposes (every function takes `&self`; a change of state is a `Commit` only the winner's is applied), `brain` arbitrates the feet, the gun and the hands apart, `rollout` weighs every move five seconds on, `schedule` plans the next minute. `replay`, `check` and `serve` play by it alone.
- `hands` is one function for the drive and the runs alike, so that what is ranked is what will be done. `control` turns a wish into the controller line: the camera law and the stick.

## Its world model

`rollout` (with `rollout::mind`, the state one run has got to) steps the feet, the ink, the lessers and the bosses. How a boss moves and shoots is in `bosslaw`, `fishlaw`, `pillar`, `beam`, `lidtop` and `rollout::{bite, bodies, hazards, lives, dying}`, a player's shot in `shot` and `gun`, the special in `special`, what shots paint in `own_paint`. All of it is our own small models with numbers measured in play.

What the bot does not know from its files or a row it estimates by itself: a look ahead in a real job does not foresee newcomers, the ink a run paints is an ellipse a shot, and HP comes back by the usual delay.

The ground: `nav` finds paths over `terrain`'s grid, up walls (`walls`) and over gaps; `navtable` has the ways of what walks where its file is loaded, else the grid's; `stands` says where a thing can be done from; `threat`, `pursuit` and `room` are tables worked out once for every pair of places; `paint` answers who holds the ink, from `ink-map` where it is read.

## The gym

`judge::gym` plays thousands of jobs an hour on the CPUs for AgentZero's `rl.waves`: `grizzco-bot gym-cut <list> <folder>` cuts moments out of kept jobs, `grizzco-bot gym <list> ...` reads a round a line from stdin, `<weights> <out> <jobs> <seed> <how> <level>`, and answers `done <n>`. The first line, `ready ... moments ...`, says the policy's sizes; change them only together with AgentZero's `gym.py`. `spawner` decides who comes, the game's way made simpler, by a hazard's numbers from `--spawn-table` (without it a rough guess of ours, so the hazards of an exam are then only roughly the game's), `judge::gym::errands` has one way of killing each kind of boss in the policy's words, `judge::gym::ahead` looks ahead over the net's moves, and `judge::gym::sets` is the net. With `GB_NET=<weights>` the live bot plays by that look instead of the tree.

## Commands

- `play`: starts jobs (`tools/emulator/new_job.py`) and plays them. Each keeps `state.bin`, `actions.jsonl`, `decisions.jsonl` and `job.json` in a numbered folder under `--out` (by default `jobs` in the data folder), with `--ink <texture socket>` the map's readings too. `--live <file>` is what the Studio's overlay reads.
- `replay <state.bin>`: a kept job's rows through the decisions, open loop. `check <file>`: saved situations, lines `<state.bin> <frame> <feet> [gun]`.
- `serve`: rows on stdin, one JSON line of what to do on stdout.
- `pursuit`, `threat`, `rooms` `<out> [tide]`: make the stage's tables.

## Files and settings

What comes from the game is never in a repository. It is in the local data folder (`$GRIZZCO_DATA`, by default `~/.local/share/grizzco-lab`): the game's tables (`gameplay_data::tables`; every command refuses to run without them), `weapons.json` (`--weapons`; without it every weapon is the Splattershot as measured), `terrain/<stage>.grid` (`--grid`, made by `export_terrain.py`), `navtable/<stage>.nav` (`--navtable`; without it what walks goes by the grid), `spawn-points.json` (`GB_SPAWN_POINTS`; where Salmonids come out, a list whose format is at `spawner::Points`; without it nobody comes in the gym's waves) and `spawn-table.json` (`--spawn-table`; the waves' numbers by hazard). The gym says at its start which of the last three it plays without. The tests need none of them: one that does returns early.

`--mem` and `--frames` are the console's sockets, by default `mem.sock` and `frames-agent.sock` in `$GRIZZCO_CONSOLE_DIR`. Both variables may be set in the env file `scripts/run.sh` loads.

Environment, all optional: `GB_NET`, `GB_NET_LOOK` and `GB_NET_TEAM` (the net, its look and how many processes share it), `GB_THREAT` and `GB_PURSUIT` (the tables above), `GB_ROADS` (the ways between places, which the gym writes at its first start), `GB_HOME_TIME` (how long eggs take home from a place, written by AgentZero's `rl.eggtime` from the `rooms` table), `GB_WORLD_DRAWS`, `GB_LOB_TRY` and `GB_GOALS` (how the gym draws its worlds and moves), `JOB_DIFFICULTY` (the job's hazard level).
