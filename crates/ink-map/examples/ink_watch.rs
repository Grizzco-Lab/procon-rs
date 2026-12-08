//! What the map reads on a running console: `ink_watch <memory socket> <texture socket> [seconds] [x z reach]`, the last
//! three naming where the floors are read between full readings.

use ink_map::{Owner, Reader};
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(memory), Some(textures)) = (args.next(), args.next()) else {
        eprintln!("usage: ink_watch <memory socket> <texture socket> [seconds]");
        std::process::exit(2);
    };
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(30);
    let reader = Reader::start(memory.into(), textures.into());
    let focus: Vec<f32> = args.filter_map(|a| a.parse().ok()).collect();
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut last = 0;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
        if let [x, z, reach] = focus[..] {
            reader.focus(x, z, reach);
        }
        let Some(map) = reader.latest() else { continue };
        if let [x, z, _] = focus[..] {
            let (owner, f) = map.owner_at(x, z);
            println!(
                "at the focus {owner:?} from f {f}, the full reading's f {}",
                map.f
            );
        }
        if map.f == last {
            continue;
        }
        last = map.f;
        let (_, _, cells) = map.grid();
        let count = |o| cells.iter().filter(|c| **c == o).count();
        println!(
            "f {} ours {} enemy {} bare {} unknown {} cells",
            map.f,
            count(Owner::Ours),
            count(Owner::Enemy),
            count(Owner::Bare),
            count(Owner::Unknown)
        );
    }
}
