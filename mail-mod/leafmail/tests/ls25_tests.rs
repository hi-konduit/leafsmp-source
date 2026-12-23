use leafmail::core::*;
use std::collections::BTreeMap;

// ---- test doubles
#[derive(Default, Clone)]
struct MemWallet {
    inv: BTreeMap<String, u32>,
    gone: bool,
}
impl MemWallet {
    fn with(items: &[(&str, u32)]) -> Self {
        Self { inv: items.iter().map(|(i, n)| (i.to_string(), *n)).collect(), gone: false }
    }
    fn n(&self, i: &str) -> u32 { *self.inv.get(i).unwrap_or(&0) }
}
impl Wallet for MemWallet {
    fn count(&self, item: &str) -> u32 { self.n(item) }
    fn take(&mut self, item: &str, n: u32) -> Vec<Stack> {
        let have = self.n(item);
        let t = have.min(n);
        if t == 0 { return vec![]; }
        self.inv.insert(item.into(), have - t);
        vec![Stack::plain(item, t)]
    }
    fn give(&mut self, s: &Stack) -> bool {
        if self.gone { return false; }
        *self.inv.entry(s.item.clone()).or_default() += s.count;
        true
    }
}
#[derive(Default)]
struct MemJournal { last: Vec<u8>, writes: usize }
impl Journal for MemJournal {
    fn persist(&mut self, b: &[u8]) -> Result<(), String> { self.last = b.to_vec(); self.writes += 1; Ok(()) }
}
/// Fails from the `n`th persist on (1-based).
struct FailFrom { n: usize, seen: usize, last: Vec<u8> }
impl FailFrom { fn new(n: usize) -> Self { Self { n, seen: 0, last: vec![] } } }
impl Journal for FailFrom {
    fn persist(&mut self, b: &[u8]) -> Result<(), String> {
        self.seen += 1;
        if self.seen >= self.n { return Err("disk full".into()); }
        self.last = b.to_vec();
        Ok(())
    }
}
/// Real atomic file journal (tmp + fsync + rename), like storage::set.
struct FileJournal(std::path::PathBuf);
impl Journal for FileJournal {
    fn persist(&mut self, b: &[u8]) -> Result<(), String> {
        use std::io::Write;
        let tmp = self.0.with_extension("tmp");
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(b).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.0).map_err(|e| e.to_string())
    }
}

const D: &str = "minecraft:diamond";
const OW: &str = "minecraft:overworld";
const PLANKS: &str = "minecraft:oak_planks";
fn alice() -> PlayerRef { PlayerRef::new("uuid-a", "Alice") }
fn bob() -> PlayerRef { PlayerRef::new("uuid-b", "Bob") }
fn p(x: i32) -> Pos { Pos::new(OW, x, 64, 0) }
fn simple(sender: PlayerRef, to: u64, c: Courier, lines: &[(&str, u32)], now: u64) -> SendReq {
    SendReq {
        sender, from_box: 0, to_box: to,
        lines: lines.iter().map(|(i, n)| (i.to_string(), *n)).collect(),
        courier: c, cod: None, note: None, now, tod_ticks: 1000,
    }
}

// ---- auto-registration
#[test]
fn two_players_never_collide_on_names() {
    let mut m = Mail::default();
    m.note_player("uuid-a", "Alice");
    m.note_player("uuid-b", "Bob");
    let (_, n1) = m.auto_register_box(&alice(), p(0)).unwrap();
    let (_, n2) = m.auto_register_box(&bob(), p(5)).unwrap();
    assert_eq!((n1.as_str(), n2.as_str()), ("alice", "bob"));
    let (_, n3) = m.auto_register_box(&alice(), p(9)).unwrap();
    let (_, n4) = m.auto_register_box(&alice(), p(11)).unwrap();
    assert_eq!((n3.as_str(), n4.as_str()), ("alice2", "alice3"));
    assert!(matches!(m.auto_register_box(&alice(), p(20)), Err(MailError::TooManyBoxes(3))));
    assert!(m.find_box("home").is_none());
    assert!(m.boxes.values().all(|b| b.marker));
    m.validate().unwrap();
}

#[test]
fn bedrock_prefix_and_lookalike_names_get_distinct_ids() {
    let mut m = Mail::default();
    let bedrock = PlayerRef::new("uuid-x", ".Alice");
    let (_, a) = m.auto_register_box(&alice(), p(0)).unwrap();
    let (_, b) = m.auto_register_box(&bedrock, p(3)).unwrap();
    assert_eq!(a, "alice");
    assert_eq!(b, "alice2");
    assert_ne!(m.find_box("alice").unwrap().owner.uuid, m.find_box("alice2").unwrap().owner.uuid);
}

#[test]
fn same_block_twice_is_refused() {
    let mut m = Mail::default();
    m.auto_register_box(&alice(), p(0)).unwrap();
    assert!(matches!(m.auto_register_box(&bob(), p(0)), Err(MailError::PosTaken)));
}

#[test]
fn player_name_is_reserved_and_send_routes_to_primary_box() {
    let mut m = Mail::default();
    m.note_player("uuid-b", "Bob");
    // Alice cannot squat "bob".
    assert!(matches!(m.register_box(&alice(), "bob", p(0)), Err(MailError::NameTaken(_))));
    let (id, _) = m.auto_register_box(&bob(), p(10)).unwrap();
    m.register_box(&bob(), "home", p(20)).unwrap();
    assert_eq!(m.resolve_target("Bob").unwrap().id, id);
    assert_eq!(m.resolve_target("bob").unwrap().name, "bob");
    assert!(matches!(m.resolve_target("nobody"), Err(MailError::NoSuchPlayer(_))));
}

// ---- /send /pigeon /bat (simple, no return mailbox)
#[test]
fn send_simple_works_without_return_box_and_conserves_items() {
    let mut m = Mail::default();
    let (bid, _) = m.auto_register_box(&bob(), p(1000)).unwrap();
    let mut w = MemWallet::with(&[(D, 5), (WHEAT_SEEDS, 3)]);
    let mut j = MemJournal::default();
    let total = |m: &Mail, w: &MemWallet, item: &str| -> u32 {
        m.parcels.values().filter(|q| !matches!(q.state, State::Claimed { .. }))
            .flat_map(|q| q.items.iter()).filter(|s| s.item == item).map(|s| s.count).sum::<u32>() + w.n(item)
    };
    let ok = m.send_simple(simple(alice(), bid, Courier::Pigeon, &[(D, 5)], 0), p(0), &mut w, &mut j).unwrap();
    assert_eq!((w.n(D), w.n(WHEAT_SEEDS)), (0, 2));
    assert_eq!((total(&m, &w, D), total(&m, &w, WHEAT_SEEDS)), (5, 2));
    let parcel = m.get(ok.id).unwrap();
    assert_eq!((parcel.from_box, parcel.from_pos.clone()), (0, Some(p(0))));
    // Pigeon: 1000 blocks / 25 = 40 s.
    assert_eq!(ok.arrive_at - ok.depart_at, 40);
    let ev = m.tick(ok.depart_at, &mut j);
    assert!(ev.iter().any(|e| e.kind == EventKind::Departed && e.at == p(0)));
    m.tick(ok.arrive_at, &mut j);
    assert_eq!(m.waiting_at(bid), 1);
    let items = m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap();
    let mut bw = MemWallet::default();
    for s in &items { bw.give(s); }
    assert_eq!(bw.n(D), 5);
    // Reload from disk: validate accepts from_box == 0.
    let (again, dropped) = Mail::from_bytes(&j.last).unwrap();
    assert!(dropped.is_empty());
    again.validate().unwrap();
}

#[test]
fn send_simple_rejects_cod_selfsend_and_missing_postage_without_side_effects() {
    let mut m = Mail::default();
    let (bid, _) = m.auto_register_box(&bob(), p(100)).unwrap();
    let (aid, _) = m.auto_register_box(&alice(), p(0)).unwrap();
    let mut j = MemJournal::default();
    let mut w = MemWallet::with(&[(D, 5), (WHEAT_SEEDS, 1)]);
    let mut cod = simple(alice(), bid, Courier::Pigeon, &[(D, 1)], 0);
    cod.cod = Some(Cod { item: D.into(), count: 1 });
    assert!(matches!(m.send_simple(cod, p(0), &mut w, &mut j), Err(MailError::NoReturnBox)));
    assert!(matches!(m.send_simple(simple(alice(), aid, Courier::Pigeon, &[(D, 1)], 0), p(0), &mut w, &mut j), Err(MailError::SelfSend)));
    // Bat needs a spider eye; Alice has none.
    let before = w.inv.clone();
    let writes = j.writes;
    let e = m.send_simple(simple(alice(), bid, Courier::Bat, &[(D, 1)], 0), p(0), &mut w, &mut j).unwrap_err();
    assert!(matches!(e, MailError::Insufficient { .. }), "{e:?}");
    assert_eq!((w.inv, j.writes, m.parcels.len()), (before, writes, 0));
}

#[test]
fn send_simple_enforces_deny_items_and_bat_is_twice_as_fast() {
    let mut m = Mail::default();
    let (bid, _) = m.auto_register_box(&bob(), p(1000)).unwrap();
    let mut j = MemJournal::default();
    let mut w = MemWallet::with(&[("minecraft:shulker_box", 1), (D, 2), (WHEAT_SEEDS, 1), (SPIDER_EYE, 1)]);
    let e = m.send_simple(simple(alice(), bid, Courier::Pigeon, &[("minecraft:shulker_box", 1)], 0), p(0), &mut w, &mut j).unwrap_err();
    assert!(matches!(e, MailError::DeniedItem(_)));
    assert_eq!(w.n("minecraft:shulker_box"), 1);
    let bat = m.send_simple(simple(alice(), bid, Courier::Bat, &[(D, 1)], 0), p(0), &mut w, &mut j).unwrap();
    assert_eq!(bat.arrive_at - bat.depart_at, 20);
    assert_eq!(w.n(SPIDER_EYE), 0);
    // Night: pigeon waits for dawn, bat does not.
    let mut night = simple(alice(), bid, Courier::Pigeon, &[(D, 1)], 0);
    night.tod_ticks = 14_000;
    let pg = m.send_simple(night, p(0), &mut w, &mut j).unwrap();
    assert!(pg.depart_at > 0);
    assert_eq!(bat.depart_at, 0);
}

#[test]
fn held_wheat_seeds_need_a_second_seed_for_postage() {
    let mut m = Mail::default();
    let (bid, _) = m.auto_register_box(&bob(), p(100)).unwrap();
    let mut j = MemJournal::default();
    let mut w = MemWallet::with(&[(WHEAT_SEEDS, 1)]);
    let e = m.send_simple(simple(alice(), bid, Courier::Pigeon, &[(WHEAT_SEEDS, 1)], 0), p(0), &mut w, &mut j).unwrap_err();
    assert!(matches!(e, MailError::Insufficient { need: 2, have: 1, .. }), "{e:?}");
    assert_eq!(w.n(WHEAT_SEEDS), 1);
}

#[test]
fn legacy_send_with_return_box_still_works() {
    let mut m = Mail::default();
    let (a, _) = m.auto_register_box(&alice(), p(0)).unwrap();
    let (b, _) = m.auto_register_box(&bob(), p(500)).unwrap();
    let mut w = MemWallet::with(&[(D, 3), (WHEAT_SEEDS, 1)]);
    let mut j = MemJournal::default();
    let mut r = simple(alice(), b, Courier::Pigeon, &[(D, 3)], 0);
    r.from_box = a;
    let ok = m.send(r, &mut w, &mut j).unwrap();
    assert_eq!(m.get(ok.id).unwrap().from_box, a);
}

// ---- break / relocate / gc
#[test]
fn breaking_an_empty_mailbox_unregisters_it() {
    let mut m = Mail::default();
    let (id, _) = m.auto_register_box(&alice(), p(0)).unwrap();
    assert!(matches!(m.block_broken(&p(0)), Some(BreakOutcome::Unregistered(b)) if b.id == id));
    assert!(m.boxes.is_empty());
    assert!(m.block_broken(&p(0)).is_none());
}

#[test]
fn breaking_a_busy_mailbox_keeps_parcels_and_placing_again_relocates() {
    let mut m = Mail::default();
    let (aid, _) = m.auto_register_box(&alice(), p(0)).unwrap();
    let (bid, _) = m.auto_register_box(&bob(), p(100)).unwrap();
    let mut w = MemWallet::with(&[(D, 1), (WHEAT_SEEDS, 1)]);
    let mut j = MemJournal::default();
    let mut r = simple(bob(), aid, Courier::Pigeon, &[(D, 1)], 0);
    r.from_box = bid;
    let mut bw = MemWallet::with(&[(D, 1), (WHEAT_SEEDS, 1)]);
    let ok = m.send(r, &mut bw, &mut j).unwrap();
    m.tick(ok.arrive_at, &mut j);
    assert_eq!(m.waiting_at(aid), 1);
    assert!(matches!(m.block_broken(&p(0)), Some(BreakOutcome::KeptBusy(_, 1))));
    assert!(m.boxes[&aid].broken);
    // Cannot send to a broken box.
    let e = m.send_simple(simple(bob(), aid, Courier::Pigeon, &[(D, 1)], 0), p(100), &mut w, &mut j).unwrap_err();
    assert!(matches!(e, MailError::NoSuchBox(_)));
    // Alice places a Mailbox elsewhere: same box, same name, new position.
    let (rid, name) = m.auto_register_box(&alice(), p(50)).unwrap();
    assert_eq!((rid, name.as_str()), (aid, "alice"));
    assert_eq!(m.boxes[&aid].pos, p(50));
    assert!(!m.boxes[&aid].broken);
    m.validate().unwrap();
}

#[test]
fn broken_box_is_garbage_collected_once_empty() {
    let mut m = Mail::default();
    let (aid, _) = m.auto_register_box(&alice(), p(0)).unwrap();
    let (bid, _) = m.auto_register_box(&bob(), p(100)).unwrap();
    let mut j = MemJournal::default();
    let mut bw = MemWallet::with(&[(D, 1), (WHEAT_SEEDS, 1)]);
    let mut r = simple(bob(), aid, Courier::Pigeon, &[(D, 1)], 0);
    r.from_box = bid;
    let ok = m.send(r, &mut bw, &mut j).unwrap();
    m.tick(ok.arrive_at, &mut j);
    m.block_broken(&p(0));
    assert!(!m.gc_broken());
    m.claim(ok.id, "uuid-a", ok.arrive_at, &mut j).unwrap();
    assert!(m.gc_broken());
    assert!(!m.boxes.contains_key(&aid));
}

// ---- right-click menu + item detection + labels
#[test]
fn menu_json_is_valid_and_has_the_four_buttons() {
    let msgs = leafmail::ux::menu_json("Alice", 2);
    assert_eq!(msgs.len(), 3);
    let vals: Vec<serde_json::Value> = msgs.iter().map(|s| serde_json::from_str(s).expect("valid JSON")).collect();
    assert!(msgs[0].contains("[LeafMail]") && msgs[0].contains("Alice's Mailbox (2 waiting)"));
    let mut clicks = vec![];
    for e in vals[1]["extra"].as_array().unwrap() {
        if let Some(c) = e.get("click_event") {
            assert!(e.get("clickEvent").is_none());
            clicks.push((e["text"].as_str().unwrap().to_string(), c["action"].as_str().unwrap().to_string(), c["command"].as_str().unwrap().to_string()));
        }
    }
    let want = [
        ("[Send Held Item]", "suggest_command", "/send "),
        ("[Check Inbox]", "run_command", "/mailbox inbox"),
        ("[Claim All]", "run_command", "/mail claim all"),
        ("[COD / Payback]", "suggest_command", "/mail send <player> pigeon cod diamond 1"),
    ];
    assert_eq!(clicks.len(), 4);
    for (got, w) in clicks.iter().zip(want) {
        assert_eq!((got.0.as_str(), got.1.as_str(), got.2.as_str()), w);
    }
    assert_eq!(vals[2]["text"], leafmail::ux::BEDROCK_TIP);
    assert!(msgs.iter().all(|s| s.len() < 4096));
}

#[test]
fn mailbox_item_detection() {
    use leafmail::ux::is_mailbox_item;
    let crafted = r#"{id:"minecraft:barrel",count:1,components:{"minecraft:custom_name":'{"text":"Mailbox","color":"gold","italic":false}',"minecraft:custom_data":{leafmail_mailbox:1b},"minecraft:item_model":"leafmail:mailbox"}}"#;
    assert!(is_mailbox_item(crafted));
    let renamed = r#"{id:"minecraft:barrel",count:1,components:{"minecraft:custom_name":'"Mailbox"',"minecraft:lore":[]}}"#;
    assert!(is_mailbox_item(renamed));
    assert!(!is_mailbox_item(r#"{id:"minecraft:barrel",count:1}"#));
    assert!(!is_mailbox_item(r#"{id:"minecraft:barrel",count:1,components:{"minecraft:lore":['"Mailbox"']}}"#));
    assert!(!is_mailbox_item(r#"{id:"minecraft:chest",count:1,components:{"minecraft:custom_data":{leafmail_mailbox:1b}}}"#));
    assert!(!is_mailbox_item("-"));
}

#[test]
fn labels_parser_and_pigeon_snbt() {
    use leafmail::ux::*;
    assert_eq!(marker_label("Alice", 0), "Alice's Mailbox");
    assert_eq!(marker_label("Alice", 3), "Alice's Mailbox (3 new!)");
    assert_eq!(marker_id(7), "lm-7");
    assert_eq!(parse_send_args("bob").unwrap(), ("bob".into(), None));
    assert_eq!(parse_send_args("bob  happy   birthday").unwrap(), ("bob".into(), Some("happy birthday".into())));
    assert!(parse_send_args("   ").is_err());
    let s = pigeon_snbt(1.5, 2.0, 3.5, "Pigeon -> bob");
    assert!(s.contains("Variant:4,") && s.contains("minecraft:parrot"));
    assert_eq!(MAILBOX_CMD, 7401.0);
    assert!(RECIPE.iter().any(|l| l.contains("P A P")) && RECIPE.iter().any(|l| l.contains("P B P")));
    let _ = PLANKS;
}
