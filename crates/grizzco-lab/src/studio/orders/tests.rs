//! What sentences become (`sentences.toml`), what an order may say, and the
//! way to the bot and back, with a stand-in that answers as the bot does

use super::model::{Read, Reader};
use super::*;
use std::collections::BTreeMap;
use std::io::Write;

/// A folder of the test's own, removed with it
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("grizzco-orders-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("orders.json")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A name as the form writes it
fn name(x: impl Serialize) -> String {
    serde_json::to_value(x).unwrap().as_str().unwrap().into()
}

/// What is asked for in short, as `sentences.toml` has it
fn short(asked: &Asked) -> String {
    if asked.cancel {
        return "cancel".into();
    }
    let mut parts = Vec::new();
    for step in &asked.steps {
        let mut words = vec![name(step.act)];
        if step.with {
            words.insert(0, "+".into());
        }
        if let Some(what) = &step.what {
            words.extend(what.eggs_of.clone());
            words.extend(what.place.map(name));
            if let Some(which) = what.which {
                words.push(what.kind.map_or("any".into(), name));
                words.push(name(which));
            }
        }
        if !step.how.is_empty() {
            let how: Vec<_> = step.how.iter().map(name).collect();
            words.push(format!("[{}]", how.join(" ")));
        }
        parts.push(words.join(" "));
    }
    let mut table = asked.table.clone();
    let mut prices = String::new();
    // The rows of one mood by its name, when they all count alike
    for (mood, rows) in [
        ("eggs", vec![Row::Egg, Row::Held, Row::Lying]),
        ("fights", vec![Row::Close, Row::Kill, Row::Hurt]),
        ("life", vec![Row::Hp, Row::Death]),
    ] {
        let x = table.get(&rows[0]).copied();
        if let Some(x) = x.filter(|_| rows.iter().all(|row| table.get(row).copied() == x)) {
            table.retain(|row, _| !rows.contains(row));
            prices += &format!(" {mood} {x}");
        }
    }
    prices.extend(table.iter().map(|(row, x)| format!(" {} {x}", name(row))));
    if !prices.is_empty() {
        parts.push(format!("table{prices}"));
    }
    if let Some(others) = asked.others.filter(|&x| x != 0.4) {
        parts.push(format!("others {others}"));
    }
    if let Some(s) = asked.until.and_then(|u| u.s).filter(|&s| s != 40) {
        parts.push(format!("{s} s"));
    }
    parts.join("; ")
}

#[test]
fn sentences_become_orders() {
    #[derive(Deserialize)]
    struct File {
        sentences: BTreeMap<String, String>,
    }
    let file: File = toml::from_str(include_str!("sentences.toml")).unwrap();
    assert!(file.sentences.len() >= 60);
    let mut wrong = Vec::new();
    for (said, wanted) in &file.sentences {
        let got = match grammar::read(said) {
            Ok(asked) => {
                asked.check().unwrap();
                short(&asked)
            }
            Err(left) => {
                assert!(
                    !left.is_empty(),
                    "{said}: nothing said of what is not understood"
                );
                String::new()
            }
        };
        if got != *wanted {
            let left = grammar::read(said).err();
            wrong.push(format!(
                "{said}\n  wanted {wanted:?}\n  got    {got:?} {left:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The order's JSON is the form the bot reads, to the letter
#[test]
fn an_order_is_written_in_the_bots_form() {
    let order = Order {
        v: VERSION,
        id: "7".into(),
        said: "kill the fish stick and bring its eggs".into(),
        asked: grammar::read("kill the fish stick and bring its eggs").unwrap(),
    };
    assert_eq!(
        serde_json::to_string(&order).unwrap(),
        concat!(
            r#"{"v":1,"id":"7","said":"kill the fish stick and bring its eggs","#,
            r#""steps":[{"do":"kill","what":{"kind":"fishstick","which":"nearest"},"worth":4.0},"#,
            r#"{"do":"bring","what":{"eggs_of":"step1"},"worth":4.0}],"#,
            r#""others":0.4,"until":{"done":true,"s":40}}"#
        )
    );
}

#[test]
fn what_the_game_has_no_meaning_for_is_refused() {
    let check = |text: &str| -> Result<()> { serde_json::from_str::<Asked>(text)?.check() };
    let step = |step: &str| check(&format!(r#"{{"steps":[{step}]}}"#));
    assert!(step(r#"{"do":"kill","what":{"kind":"eel","which":"aim"}}"#).is_ok());
    assert!(step(r#"{"do":"kill","what":{"which":"all"},"how":["quiet"]}"#).is_ok());
    assert!(check(r#"{"cancel":true}"#).is_ok());
    assert!(check(r#"{"table":{"egg":2}}"#).is_ok());
    for bad in [
        r#"{"do":"kill"}"#,
        r#"{"do":"kill","what":{"kind":"eel"}}"#,
        r#"{"do":"kill","what":{"kind":"whale","which":"nearest"}}"#,
        r#"{"do":"kill","what":{"kind":"eggs","which":"nearest"}}"#,
        r#"{"do":"kill","what":{"kind":"eel","which":"here"}}"#,
        r#"{"do":"kill","what":{"kind":"eel","which":"nearest"},"worth":1000}"#,
        r#"{"do":"kill","what":{"kind":"eel","which":"nearest"},"how":["throw"]}"#,
        r#"{"do":"lure","what":{"kind":"chum","which":"nearest"}}"#,
        r#"{"do":"bring","what":{"kind":"eel","which":"nearest"}}"#,
        r#"{"do":"bring","what":{"eggs_of":"step1"}}"#,
        r#"{"do":"hold"}"#,
        r#"{"do":"hold","what":{"place":"all"}}"#,
        r#"{"do":"paint","what":{"kind":"eel","which":"nearest"}}"#,
        r#"{"do":"dance"}"#,
        r#"{"do":"special","with":true}"#,
    ] {
        assert!(step(bad).is_err(), "{bad}");
    }
    assert!(check("{}").is_err());
    assert!(check(r#"{"table":{}}"#).is_err());
    assert!(check(r#"{"cancel":true,"table":{"egg":2}}"#).is_err());
    assert!(check(r#"{"table":{"egg":2},"until":{"s":100000}}"#).is_err());
    assert!(check(r#"{"table":{"egg":40}}"#).is_err());
    assert!(check(r#"{"table":{"luck":2}}"#).is_err());
}

/// A model that says the same of every sentence
struct Says(fn() -> Result<Read>);

impl Reader for Says {
    fn read(&self, _: &str) -> Result<Read> {
        (self.0)()
    }
}

#[test]
fn an_order_goes_out_whole_and_what_nobody_understands_does_not() {
    let folder = Folder::new("send");
    let file = folder.file();
    let orders = Orders::new(file.clone(), None);
    assert_eq!(orders.state()["order"], Value::Null);
    let Heard::Sent { order, by } = orders.say(" kill the eel ").unwrap() else {
        panic!("not sent")
    };
    assert_eq!((order.said.as_str(), by), ("kill the eel", "words"));
    let sent = std::fs::read_to_string(&file).unwrap();
    assert_eq!(sent, serde_json::to_string(&order).unwrap());
    // Neither the grammar nor a model that is not there
    let unclear = orders.say("sing me a song").unwrap();
    assert!(matches!(unclear, Heard::Unclear { silent: false, .. }));
    assert!(orders.say("  ").is_err());
    assert!(orders.say(&"a".repeat(LONGEST + 1)).is_err());
    // The model does not either, or says nothing in time
    let deaf = Orders::new(
        file.clone(),
        Some(Box::new(Says(|| Ok(Read::Unclear(Some("a song".into())))))),
    );
    let unclear = deaf.say("sing me a song").unwrap();
    assert!(matches!(unclear, Heard::Unclear { why: Some(why), .. } if why == "a song"));
    let late = Orders::new(file.clone(), Some(Box::new(Says(|| bail!("no answer")))));
    assert!(matches!(
        late.say("sing me a song").unwrap(),
        Heard::Unclear { silent: true, .. }
    ));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), sent);
    // The model does
    let clever = Orders::new(
        file.clone(),
        Some(Box::new(Says(|| {
            Ok(Read::Asked(grammar::read("kill the lid").unwrap()))
        }))),
    );
    assert!(matches!(
        clever.say("the flat one, you know").unwrap(),
        Heard::Sent { by: "model", .. }
    ));
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"lid\""));
}

/// A sentence the model still reads gives way to the next one
#[test]
fn a_slow_answer_does_not_undo_a_later_order() {
    let folder = Folder::new("overtaken");
    let orders = Orders::new(
        folder.file(),
        Some(Box::new(Says(|| {
            std::thread::sleep(core::time::Duration::from_millis(300));
            Ok(Read::Asked(grammar::read("kill the lid").unwrap()))
        }))),
    );
    let slow = Arc::clone(&orders);
    let slow = std::thread::spawn(move || slow.say("the flat one, you know").unwrap());
    while orders.count.load(Ordering::SeqCst) == 0 {
        std::thread::yield_now();
    }
    orders.say("cancel").unwrap();
    assert_eq!(slow.join().unwrap(), Heard::Overtaken);
    assert_eq!(orders.state()["order"]["cancel"], true);
}

/// The sliders write the same order a mood does, and all of them back at 1
/// are no order
#[test]
fn a_hand_on_the_table_is_an_order_too() {
    let folder = Folder::new("hand");
    let orders = Orders::new(folder.file(), None);
    let table = |rows: &[(Row, f64)]| rows.iter().copied().collect::<Table>();
    let rows = table(&[(Row::Egg, 4.0), (Row::Kill, 1.0)]);
    let Heard::Sent { order, by } = orders.set(rows, Some(30)).unwrap() else {
        panic!("not sent")
    };
    assert_eq!((order.said.as_str(), by), ("", "hand"));
    assert_eq!(short(&order.asked), "table egg 4; 30 s");
    let sent = orders.state()["order"].clone();
    assert_eq!(sent["table"], json!({"egg": 4.0}));
    assert_eq!(sent["until"], json!({"s": 30}));
    assert!(sent.get("steps").is_none());
    assert!(orders.set(table(&[(Row::Egg, 0.0)]), None).is_err());
    orders.set(table(&[(Row::Egg, 1.0)]), Some(30)).unwrap();
    assert_eq!(orders.state()["order"]["cancel"], true);
}

/// The stand-in for the bot: reads the order and appends its answers
fn answer(file: &Path, states: &[&str]) {
    let order: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let mut said = file.as_os_str().to_os_string();
    said.push(".said");
    let mut said = File::options()
        .create(true)
        .append(true)
        .open(said)
        .unwrap();
    for state in states {
        writeln!(
            said,
            "{}",
            json!({"id": order["id"], "state": state, "step": 1})
        )
        .unwrap();
    }
}

#[test]
fn the_answers_shown_are_the_orders_own() {
    let folder = Folder::new("answers");
    let orders = Orders::new(folder.file(), None);
    let states = || -> Vec<String> {
        let state = orders.state();
        let answers = state["answers"].as_array().unwrap();
        answers
            .iter()
            .map(|a| a["state"].as_str().unwrap().into())
            .collect()
    };
    orders.say("kill the eel").unwrap();
    assert!(states().is_empty());
    answer(&folder.file(), &["taken", "doing"]);
    assert_eq!(states(), ["taken", "doing"]);
    // A line half written, and the answers of a long evening before it
    let mut said = File::options()
        .append(true)
        .open(orders.said_file())
        .unwrap();
    let old = json!({"id": "1", "state": "done", "what": "x".repeat(100)}).to_string();
    for _ in 0..1000 {
        writeln!(said, "{old}").unwrap();
    }
    std::thread::sleep(core::time::Duration::from_millis(2));
    orders.say("cancel").unwrap();
    answer(&folder.file(), &["over"]);
    write!(said, r#"{{"id":"#).unwrap();
    assert_eq!(states(), ["over"]);
    // What the rows are worth is told once, by whichever answer
    assert_eq!(orders.state()["pay"], Value::Null);
    writeln!(said, "\n{}", json!({"id": "0", "pay": {"egg": 1.0}})).unwrap();
    assert_eq!(orders.state()["pay"], json!({"egg": 1.0}));
    assert_eq!(states(), ["over"]);
}
