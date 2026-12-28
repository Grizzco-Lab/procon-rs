//! The charts' arithmetic against a record read off the game, and the grid on a made-up atlas.

use super::*;

/// A record and its transform as guest memory holds them
fn record(code: u8, low: [f32; 3], high: [f32; 3], affine: [f32; 6]) -> Chart {
    let mut bytes = alloc::vec![0_u8; Chart::RECORD_BYTES];
    for (i, v) in low.iter().chain(high.iter()).enumerate() {
        bytes[0x3c + i * 4..0x40 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    bytes[0x54] = code;
    let transform: Vec<u8> = affine.iter().flat_map(|v| v.to_le_bytes()).collect();
    Chart::from_guest(&bytes, &transform)
}

/// Spawning Grounds' main floor, surface 134, as read from the running game
fn main_floor() -> Chart {
    record(
        40,
        [-77.51296, -74.64761, 5.0],
        [78.86546, 66.0001, 17.55475],
        [0.0, -0.0025, 0.18781249, 0.0025, 0.0, 0.1965625],
    )
}

#[test]
fn axes_are_the_games() {
    let [u, v, n] = axes_of(40);
    assert_eq!(u, [1.0, 0.0, 0.0]);
    assert!((v[2] + 1.0).abs() < 1e-5 && v[0].abs() < 1e-5);
    assert!((n[1] - 1.0).abs() < 1e-5);
    // A wall, facing +x
    let [u, v, n] = axes_of(26);
    assert!((u[2] + 1.0).abs() < 1e-5);
    assert!((v[1] - 1.0).abs() < 1e-5);
    assert!((n[0] - 1.0).abs() < 1e-5);
}

#[test]
fn the_centre_of_a_chart_is_its_translation() {
    let c = main_floor();
    let centre = c.centre();
    let (column, row) = c.texel(centre[0], centre[1], 3200, 3200).unwrap();
    assert_eq!(column, 601);
    assert_eq!(row, 3199 - 629);
}

#[test]
fn a_texel_comes_back_from_the_world() {
    let c = main_floor();
    for (x, z) in [(-20.5_f32, 13.25_f32), (40.0, -30.0), (0.0, 0.0)] {
        let (column, row) = c.texel(x, -z, 3200, 3200).unwrap();
        let (bx, bz) = c.world_of(column, row, 3200, 3200).unwrap();
        // Half a texel at 8 to the unit, and a rounding
        assert!(
            (bx - x).abs() < 0.13 && (bz - z).abs() < 0.13,
            "{x} {z}: {bx} {bz}"
        );
    }
}

/// An atlas with a patch of paint round a world place
fn painted(c: &Chart, x: f32, z: f32, radius: f32, scores: [u8; 2]) -> Vec<u8> {
    let mut pixels = alloc::vec![0_u8; 3200 * 3200 * 2];
    let steps = (radius * 16.0) as i32;
    for a in -steps..=steps {
        for b in -steps..=steps {
            let (px, pz) = (x + a as f32 / 16.0, z + b as f32 / 16.0);
            let (column, row) = c.texel(px, -pz, 3200, 3200).unwrap();
            pixels[(row * 3200 + column) * 2..][..2].copy_from_slice(&scores);
        }
    }
    pixels
}

#[test]
fn the_grid_says_who_holds_a_floor() {
    let c = main_floor();
    let charts = Arc::new(alloc::vec![c.clone()]);
    let ours = InkMap::new(
        7,
        0,
        3200,
        3200,
        painted(&c, -20.0, 10.0, 2.0, [255, 0]),
        charts.clone(),
    );
    assert_eq!(ours.f, 7);
    assert_eq!(ours.owner(-20.0, 10.0), Owner::Ours);
    assert_eq!(ours.owner(-20.0, 20.0), Owner::Bare);
    assert_eq!(ours.owner(120.0, 120.0), Owner::Unknown);
    assert_eq!(
        ours.owner(-20.0, 10.0),
        ours.owner_on([-20.0, 9.0, 10.0], [0.0, 1.0, 0.0])
    );
    let enemy = InkMap::new(
        8,
        0,
        3200,
        3200,
        painted(&c, 30.0, -10.0, 2.0, [0, 200]),
        charts,
    );
    assert_eq!(enemy.owner(30.0, -10.0), Owner::Enemy);
    assert_eq!(
        enemy.owner_on([30.0, 9.0, -10.0], [0.0, 1.0, 0.0]),
        Owner::Enemy
    );
    // Under the plane's height a point is not on this chart
    assert_eq!(
        enemy.owner_on([30.0, 1.0, -10.0], [0.0, 1.0, 0.0]),
        Owner::Unknown
    );
    // Nor facing another way
    assert_eq!(
        enemy.owner_on([30.0, 9.0, -10.0], [1.0, 0.0, 0.0]),
        Owner::Unknown
    );
}

#[test]
fn a_jobs_colours_are_read_as_the_game_holds_them() {
    let team = |c: [f32; 4]| -> Vec<u8> { c.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let (ours, enemy) = (team([1.0, 0.5, 0.0, 1.0]), team([0.0, 0.25, 0.2, 1.0]));
    assert_eq!(
        Colours::from_guest(&ours, &enemy),
        Some(Colours {
            ours: [255, 128, 0],
            enemy: [0, 64, 51]
        })
    );
    // Not colours: not yet set, or memory that is something else
    assert_eq!(Colours::from_guest(&team([0.0; 4]), &team([0.0; 4])), None);
    assert_eq!(
        Colours::from_guest(&team([f32::NAN, 0.0, 0.0, 1.0]), &enemy),
        None
    );
    assert_eq!(
        Colours::from_guest(&team([9.0, 0.0, 0.0, 1.0]), &enemy),
        None
    );
}

#[test]
fn a_score_under_the_games_test_holds_nothing() {
    assert_eq!(holder(76, 0), Owner::Bare);
    assert_eq!(holder(77, 0), Owner::Ours);
    assert_eq!(holder(100, 200), Owner::Enemy);
    assert_eq!(holder(90, 90), Owner::Ours);
}

#[test]
fn a_column_s_side_says_where_its_ink_stops_and_goes_on() {
    let top = ColumnInk::painted(140, 5, 1, 0.0, 10.0);
    assert_eq!(
        top.side(1, 0.5, 10.0),
        SideInk {
            from: 10.0,
            to: 10.0
        }
    );
    assert_eq!(top.side(0, 0.5, 10.0).from, 0.5);
    let upper = ColumnInk::painted(140, 5, 1, 4.0, 10.0);
    let ink = upper.side(1, 0.5, 10.0);
    assert_eq!((ink.from, ink.to), (0.5, 4.0));
    let lower = ColumnInk::painted(140, 5, 1, 0.0, 6.0);
    let ink = lower.side(1, 0.5, 10.0);
    assert_eq!((ink.from, ink.to), (6.0, 10.0));
}

#[test]
fn a_side_is_named_by_its_way_off_the_fish_stick_s_forward() {
    let forward = [-1.0, 0.0];
    for side in 0..4 {
        assert_eq!(column_side(forward, side_way(forward, side)), side);
    }
    // Forward -x, shots from -z went on the rows of the side a quarter turn on
    assert_eq!(column_side(forward, [0.1, -0.99]), 1);
    // Forward +x, shots from +x and a little -z: the side it faces
    assert_eq!(column_side([1.0, 0.0], [0.94, -0.34]), 0);
}

#[test]
fn a_rectangle_read_again_has_its_cells_say_what_it_holds_from_its_frame() {
    // Ours at (10, 10) in the full reading, then the floors round (20, 20) read again with ours painted there
    let map = test_map(5, (10.0, 10.0), (-30.0, -30.0));
    assert_eq!(map.owner(20.0, 20.0), Owner::Bare);
    let (width, height) = map.size();
    let rect = map.charts()[0]
        .rectangle_in([18.0, 18.0, 22.0, 22.0], width, height)
        .expect("the floor holds it");
    let mut atlas = (*map.pixels).clone();
    for row in rect.1[0]..rect.1[1] {
        for column in rect.0[0]..rect.0[1] {
            atlas[(row * width + column) * 2] = 255;
        }
    }
    let next = map.with_rectangle(9, &atlas, rect);
    assert_eq!(next.owner(20.0, 20.0), Owner::Ours);
    assert_eq!(next.owner_at(20.0, 20.0), (Owner::Ours, 9));
    // What it did not read keeps the full reading's word and frame
    assert_eq!(next.owner_at(10.0, 10.0), (Owner::Ours, 5));
    assert_eq!(next.owner_at(-30.0, -30.0), (Owner::Enemy, 5));
    // A full reading older than the rectangle leaves its cells as the rectangle had them
    let mut full = test_map(7, (10.0, 10.0), (-30.0, -30.0));
    full.keep_newer(&next);
    assert_eq!(full.owner_at(20.0, 20.0), (Owner::Ours, 9));
    assert_eq!(full.owner_at(-30.0, -30.0), (Owner::Enemy, 7));
}

#[test]
fn a_rectangle_read_again_counts_its_cells_over_every_floor_over_them() {
    // The main floor, ours round (20, 20), and a second floor over the same ground with a place of its own in the atlas, bare
    let (width, height) = (3200, 3200);
    let ground = main_floor();
    let over = record(
        40,
        [15.0, -25.0, 5.0],
        [25.0, -15.0, 17.55475],
        [0.0025, 0.0, 0.8, 0.0, 0.0025, 0.8],
    );
    let mut pixels = alloc::vec![0_u8; width * height * 2];
    for a in -32..=32 {
        for b in -32..=32 {
            let (u, v) = (20.0 + a as f32 / 16.0, -(20.0 + b as f32 / 16.0));
            if let Some((column, row)) = ground.texel(u, v, width, height) {
                pixels[(row * width + column) * 2] = 255;
            }
        }
    }
    let rect = over
        .rectangle_in([18.0, 18.0, 22.0, 22.0], width, height)
        .expect("the second floor holds it");
    let (ground_columns, _) = ground.rectangle(width, height);
    assert!(rect.0[0] >= ground_columns[1], "apart in the atlas");
    let map = InkMap::new(
        5,
        0,
        width,
        height,
        pixels.clone(),
        Arc::new(alloc::vec![ground, over]),
    );
    assert_eq!(map.owner(20.0, 20.0), Owner::Ours);
    // The second floor's place read again, nothing changed: the cells it touches keep the main floor's texels
    let next = map.with_rectangles(9, &pixels, &[rect]);
    assert_eq!(next.owner_at(20.0, 20.0), (Owner::Ours, 9));
}

#[test]
fn a_batch_of_rectangles_reads_as_its_rectangles_one_after_another() {
    let map = test_map(5, (10.0, 10.0), (-30.0, -30.0));
    let (width, height) = map.size();
    let rect = |s: [f32; 4]| {
        map.charts()[0]
            .rectangle_in(s, width, height)
            .expect("the floor holds it")
    };
    let (a, b) = (
        rect([18.0, 18.0, 22.0, 22.0]),
        rect([-32.0, -32.0, -28.0, -28.0]),
    );
    let mut atlas = (*map.pixels).clone();
    for r in [a, b] {
        for row in r.1[0]..r.1[1] {
            for column in r.0[0]..r.0[1] {
                atlas[(row * width + column) * 2] = 255;
                atlas[(row * width + column) * 2 + 1] = 0;
            }
        }
    }
    let one_by_one = map
        .with_rectangle(9, &atlas, a)
        .with_rectangle(9, &atlas, b);
    let batch = map.with_rectangles(9, &atlas, &[a, b]);
    for q in [(20.0, 20.0), (-30.0, -30.0), (10.0, 10.0)] {
        assert_eq!(batch.owner_at(q.0, q.1), one_by_one.owner_at(q.0, q.1));
    }
    assert_eq!(batch.owner_at(-30.0, -30.0), (Owner::Ours, 9));
}

/// Two readings alike in everything the bot asks of them
fn same_reading(a: &InkMap, b: &InkMap) {
    assert_eq!((a.f, a.n, a.t_ns, a.colours), (b.f, b.n, b.t_ns, b.colours));
    assert!(
        a.cells == b.cells && a.cell_f == b.cell_f,
        "the floors differ at {}",
        a.n
    );
    assert!(a.pixels == b.pixels, "the walls' pixels differ at {}", a.n);
    assert_eq!(a.charts.len(), b.charts.len());
    for (x, y) in a.charts.iter().zip(b.charts.iter()) {
        assert_eq!(x.words(), y.words());
    }
    assert_eq!(a.columns.len(), b.columns.len());
    for (x, y) in a.columns.iter().zip(&b.columns) {
        assert!(x.record == y.record && x.f == y.f && x.pixels == y.pixels);
    }
}

#[test]
fn a_journal_makes_the_readers_readings_again_at_their_numbers() {
    use crate::journal::Writer;
    let path = std::env::temp_dir().join(format!("ink-journal-test-{}", std::process::id()));
    let mut kept = Writer::create(&path);
    let mut made = Vec::new();
    // A full reading into an empty copy, a Fish Stick standing
    let base = test_map(5, (10.0, 10.0), (-30.0, -30.0));
    let (width, height) = base.size();
    let charts = Arc::clone(&base.charts);
    let mut atlas = Vec::new();
    let read = (*base.pixels).clone();
    let before = core::mem::replace(&mut atlas, read.clone());
    let mut map = InkMap::new(5, 50, width, height, read, Arc::clone(&charts));
    map.columns = alloc::vec![ColumnInk::painted(3, 5, 1, 0.5, 2.0)];
    map.colours = Some(Colours {
        ours: [1, 2, 3],
        enemy: [4, 5, 6],
    });
    kept.number(&mut map);
    kept.full(&map, false, &before, &atlas);
    let mut latest = Arc::new(map);
    made.push(Arc::clone(&latest));
    // A rectangle read again, ours painted in it
    let rect = charts[0]
        .rectangle_in([18.0, 18.0, 22.0, 22.0], width, height)
        .expect("the floor holds it");
    let mut pixels = Vec::new();
    for row in rect.1[0]..rect.1[1] {
        for column in rect.0[0]..rect.0[1] {
            let at = (row * width + column) * 2;
            pixels.extend_from_slice(if column % 3 == 0 {
                &[255, 0]
            } else {
                &atlas[at..at + 2]
            });
        }
    }
    kept.rects(9, &[rect], width, &atlas, &pixels);
    let line = (rect.0[1] - rect.0[0]) * 2;
    for (k, row) in (rect.1[0]..rect.1[1]).enumerate() {
        let at = (row * width + rect.0[0]) * 2;
        atlas[at..at + line].copy_from_slice(&pixels[k * line..(k + 1) * line]);
    }
    let mut next = latest.with_rectangle(9, &atlas, rect);
    kept.number(&mut next);
    latest = Arc::new(next);
    made.push(Arc::clone(&latest));
    // A full reading older than the rectangle, keeping its cells, the enemy's at the middle now and the Fish Stick painted higher
    let read = (*test_map(7, (10.0, 10.0), (0.0, 0.0)).pixels).clone();
    let mut map = InkMap::new(7, 70, width, height, read.clone(), Arc::clone(&charts));
    map.columns = alloc::vec![ColumnInk::painted(3, 7, 1, 0.5, 4.0)];
    map.keep_newer(&latest);
    kept.number(&mut map);
    kept.full(&map, true, &atlas, &read);
    latest = Arc::new(map);
    made.push(Arc::clone(&latest));
    // The sockets lost, and a full reading into a new copy with charts of its own
    kept.none();
    let read = (*test_map(20, (-5.0, 3.0), (30.0, 30.0)).pixels).clone();
    let mut map = InkMap::new(
        20,
        200,
        width,
        height,
        read.clone(),
        Arc::new((*charts).clone()),
    );
    kept.number(&mut map);
    kept.full(&map, false, &[], &read);
    made.push(Arc::new(map));
    drop(kept);
    let mut journal = Journal::open(&path).unwrap().expect("a journal");
    for m in &made {
        let again = journal.at(m.n).expect("its reading");
        same_reading(m, &again);
    }
    // Asked again for the last, the same; for one passed, none
    assert_eq!(journal.at(made[3].n).map(|m| m.n), Some(made[3].n));
    assert!(journal.at(made[1].n).is_none());
    // A small journal: the full readings' runs and not their atlases
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size < 200_000, "{size} bytes");
    std::fs::remove_file(&path).unwrap();
    assert!(Journal::open(&path).unwrap().is_none());
}
