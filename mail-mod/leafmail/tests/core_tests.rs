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
fn alice() -> PlayerRef { PlayerRef::new("uuid-a", "Alice") }
fn bob() -> PlayerRef { PlayerRef::new("uuid-b", "Bob") }

/// Alice box at origin, Bob box 10_000 blocks east.
fn world() -> (Mail, u64, u64) {
    let mut m = Mail::default();
    let a = m.register_box(&alice(), "alice-home", Pos::new(OW, 0, 64, 0)).unwrap();
    let b = m.register_box(&bob(), "bob-home", Pos::new(OW, 10_000, 64, 0)).unwrap();
    (m, a, b)
}
fn req(a: u64, b: u64, courier: Courier, lines: &[(&str, u32)], cod: Option<Cod>, now: u64) -> SendReq {
    SendReq {
        sender: alice(), from_box: a, to_box: b,
        lines: lines.iter().map(|(i, n)| (i.to_string(), *n)).collect(),
        courier, cod, note: Some("hi".into()), now, tod_ticks: 1000,
    }
}
fn cod16() -> Option<Cod> { Some(Cod { item: D.into(), count: 16 }) }

// ---- 1 mailbox registration
#[test]
fn register_collisions_and_limits() {
    let (mut m, _, _) = world();
    assert_eq!(m.register_box(&bob(), "Alice-Home", Pos::new(OW, 5, 5, 5)), Err(MailError::NameTaken("alice-home".into())));
    assert_eq!(m.register_box(&bob(), "x", Pos::new(OW, 5, 5, 5)), Err(MailError::BadName("x".into())));
    assert_eq!(m.register_box(&bob(), "bad name", Pos::new(OW, 5, 5, 5)), Err(MailError::BadName("bad name".into())));
    assert_eq!(m.register_box(&bob(), "other", Pos::new(OW, 0, 64, 0)), Err(MailError::PosTaken));
    m.register_box(&bob(), "bob-2", Pos::new(OW, 1, 1, 1)).unwrap();
    m.register_box(&bob(), "bob-3", Pos::new(OW, 2, 2, 2)).unwrap();
    assert_eq!(m.register_box(&bob(), "bob-4", Pos::new(OW, 3, 3, 3)), Err(MailError::TooManyBoxes(3)));
}

// ---- 2 ownership, rename, remove
#[test]
fn ownership_rename_remove() {
    let (mut m, a, b) = world();
    assert_eq!(m.rename_box("uuid-b", "alice-home", "stolen"), Err(MailError::NotOwner));
    assert_eq!(m.remove_box("uuid-b", "alice-home"), Err(MailError::NotOwner));
    assert_eq!(m.rename_box("uuid-a", "alice-home", "bob-home"), Err(MailError::NameTaken("bob-home".into())));
    m.rename_box("uuid-a", "alice-home", "nest").unwrap();
    assert!(m.find_box("nest").is_some() && m.find_box("alice-home").is_none());
    // pending parcel pins both boxes (rename keeps ids, so parcel stays valid)
    let mut w = MemWallet::with(&[(D, 5), (WHEAT_SEEDS, 1)]);
    let mut j = MemJournal::default();
    let ok = m.send(req(a, b, Courier::Pigeon, &[(D, 5)], None, 0), &mut w, &mut j).unwrap();
    assert_eq!(m.remove_box("uuid-b", "bob-home"), Err(MailError::BoxBusy(1)));
    assert_eq!(m.remove_box("uuid-a", "nest"), Err(MailError::BoxBusy(1)));
    m.tick(1_000_000, &mut j);
    m.claim(ok.id, "uuid-b", 1_000_000, &mut j).unwrap();
    m.remove_box("uuid-b", "bob-home").unwrap();
}

// ---- 3 ETA: pigeon vs 2x bat
#[test]
fn eta_pigeon_25_vs_bat_50() {
    let (m, _, _) = world();
    let a = Pos::new(OW, 0, 64, 0);
    let b = Pos::new(OW, 10_000, 64, 0);
    assert_eq!(m.eta_secs(&a, &b, Courier::Pigeon), 400); // 10000/25
    assert_eq!(m.eta_secs(&a, &b, Courier::Bat), 200); // 10000/50
    assert_eq!(m.eta_secs(&a, &b, Courier::Pigeon), 2 * m.eta_secs(&a, &b, Courier::Bat));
    assert_eq!(Courier::Pigeon.fee_item(), WHEAT_SEEDS);
    assert_eq!(Courier::Bat.fee_item(), SPIDER_EYE);
}

// ---- 4 ETA edge cases: tiny, huge, cross-dimension
#[test]
fn eta_clamps_and_cross_dimension() {
    let (m, _, _) = world();
    let a = Pos::new(OW, 0, 64, 0);
    assert_eq!(m.eta_secs(&a, &Pos::new(OW, 1, 64, 0), Courier::Bat), 5); // min clamp
    assert_eq!(m.eta_secs(&a, &Pos::new(OW, 29_000_000, 64, 0), Courier::Pigeon), 6 * 3600); // max clamp
    let nether = Pos::new("minecraft:the_nether", 100, 64, 0); // = 800 overworld blocks
    assert_eq!(m.distance(&a, &nether), 800.0 + 500.0);
    assert_eq!(m.eta_secs(&a, &nether, Courier::Pigeon), 52);
}

// ---- 5 day/night gating
#[test]
fn pigeon_waits_for_dawn_bat_does_not() {
    let (m, _, _) = world();
    assert_eq!(m.departure_delay(Courier::Pigeon, 6000), 0);
    assert_eq!(m.departure_delay(Courier::Pigeon, 12_000), 600); // (24000-12000)/20
    assert_eq!(m.departure_delay(Courier::Pigeon, 18_000), 300);
    assert_eq!(m.departure_delay(Courier::Bat, 18_000), 0);
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 1), (WHEAT_SEEDS, 1), (SPIDER_EYE, 1)]);
    let mut j = MemJournal::default();
    let mut r = req(a, b, Courier::Pigeon, &[(D, 1)], None, 100);
    r.tod_ticks = 18_000;
    let ok = m.send(r, &mut w, &mut j).unwrap();
    assert_eq!(ok.depart_at, 400);
    assert_eq!(ok.arrive_at, 800);
}

// ---- 6 send debits atomically + fee
#[test]
fn send_debits_items_and_fee() {
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 20), (WHEAT_SEEDS, 3)]);
    let mut j = MemJournal::default();
    let ok = m.send(req(a, b, Courier::Pigeon, &[(D, 20)], None, 0), &mut w, &mut j).unwrap();
    assert_eq!((w.n(D), w.n(WHEAT_SEEDS)), (0, 2));
    assert_eq!(m.get(ok.id).unwrap().state, State::InTransit);
    assert_eq!(j.writes, 2); // write-ahead intent + commit
}

// ---- 7 insufficient leaves wallet untouched
#[test]
fn send_insufficient_changes_nothing() {
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 20)]); // no seeds
    let mut j = MemJournal::default();
    let e = m.send(req(a, b, Courier::Pigeon, &[(D, 20)], None, 0), &mut w, &mut j).unwrap_err();
    assert!(matches!(e, MailError::Insufficient { .. }));
    assert_eq!(w.n(D), 20);
    assert!(m.parcels.is_empty());
    assert_eq!(j.writes, 0);
    // fee item counted together with packed item of the same id
    let mut w = MemWallet::with(&[(WHEAT_SEEDS, 5)]);
    let e = m.send(req(a, b, Courier::Pigeon, &[(WHEAT_SEEDS, 5)], None, 0), &mut w, &mut j).unwrap_err();
    assert_eq!(e, MailError::Insufficient { item: WHEAT_SEEDS.into(), have: 5, need: 6 });
}

// ---- 8 persist failure refunds
#[test]
fn send_persist_failure_refunds_and_rolls_back() {
    let (mut m, a, b) = world();
    let before_next = m.next_id;
    for fail_at in [1, 2] {
        let mut w = MemWallet::with(&[(D, 20), (WHEAT_SEEDS, 1)]);
        let mut j = FailFrom::new(fail_at);
        let e = m.send(req(a, b, Courier::Pigeon, &[(D, 20)], None, 0), &mut w, &mut j).unwrap_err();
        assert!(matches!(e, MailError::Persist(_)));
        assert_eq!((w.n(D), w.n(WHEAT_SEEDS)), (20, 1), "fail_at {fail_at}");
        assert!(m.parcels.is_empty());
        assert_eq!(m.next_id, before_next);
    }
}

// ---- 9 plain delivery then claim
#[test]
fn plain_delivery_and_claim() {
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 7), (SPIDER_EYE, 1)]);
    let mut j = MemJournal::default();
    let ok = m.send(req(a, b, Courier::Bat, &[(D, 7)], None, 0), &mut w, &mut j).unwrap();
    assert!(m.tick(ok.arrive_at - 1, &mut j).iter().all(|e| e.kind != EventKind::Arrived));
    let ev = m.tick(ok.arrive_at, &mut j);
    assert!(ev.iter().any(|e| e.kind == EventKind::Arrived && e.notify.uuid == "uuid-b"));
    assert_eq!(m.inbox("uuid-b").len(), 1);
    let items = m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap();
    assert_eq!(items, vec![Stack::plain(D, 7)]);
    assert!(m.inbox("uuid-b").is_empty());
}

// ---- helper: send a COD parcel and let it arrive
fn cod_in_escrow() -> (Mail, u64, u64, MemWallet, MemJournal, SendOk) {
    let (mut m, a, b) = world();
    let mut aw = MemWallet::with(&[("minecraft:netherite_ingot", 3), (SPIDER_EYE, 1)]);
    let mut j = MemJournal::default();
    let ok = m.send(req(a, b, Courier::Bat, &[("minecraft:netherite_ingot", 3)], cod16(), 0), &mut aw, &mut j).unwrap();
    let ev = m.tick(ok.arrive_at, &mut j);
    assert!(ev.iter().any(|e| e.kind == EventKind::ArrivedLocked));
    (m, a, b, aw, j, ok)
}

// ---- 10 COD locked; claim blocked; insufficient funds
#[test]
fn cod_locked_blocks_claim_and_rejects_insufficient_funds() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    assert_eq!(m.get(ok.id).unwrap().state, State::DeliveredLocked);
    assert!(matches!(m.claim(ok.id, "uuid-b", 0, &mut j), Err(MailError::WrongState(_))));
    let mut bw = MemWallet::with(&[(D, 15)]);
    let snap = m.to_bytes();
    let e = m.accept(ok.id, "uuid-b", ok.arrive_at + 1, &mut bw, &mut j).unwrap_err();
    assert_eq!(e, MailError::Insufficient { item: D.into(), have: 15, need: 16 });
    assert_eq!(bw.n(D), 15);
    assert_eq!(m.to_bytes(), snap, "state untouched");
}

// ---- 11 accept swaps atomically and sends payment on return courier
#[test]
fn cod_accept_swaps_items_and_pays_seller() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    let mut bw = MemWallet::with(&[(D, 20)]);
    let now = ok.arrive_at + 10;
    let pay = m.accept(ok.id, "uuid-b", now, &mut bw, &mut j).unwrap();
    assert_eq!(bw.n(D), 4);
    assert_eq!(m.get(ok.id).unwrap().state, State::DeliveredOpen);
    let items = m.claim(ok.id, "uuid-b", now, &mut j).unwrap();
    assert_eq!(items, vec![Stack::plain("minecraft:netherite_ingot", 3)]);
    let p = m.get(pay).unwrap().clone();
    assert_eq!((p.kind, p.state.clone(), p.recipient.uuid.as_str()), (Kind::Payment, State::InTransit, "uuid-a"));
    assert_eq!(p.courier, Courier::Bat);
    let ev = m.tick(p.arrive_at, &mut j);
    assert!(ev.iter().any(|e| e.parcel == pay && e.kind == EventKind::Arrived && e.notify.uuid == "uuid-a"));
    let got = m.claim(pay, "uuid-a", p.arrive_at, &mut j).unwrap();
    assert_eq!(got.iter().map(|s| s.count).sum::<u32>(), 16);
}

// ---- 12 reject returns to sender; COD voided
#[test]
fn cod_reject_returns_parcel_to_sender() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    assert_eq!(m.reject(ok.id, "uuid-a", 0, &mut j), Err(MailError::NotYours));
    m.reject(ok.id, "uuid-b", ok.arrive_at + 5, &mut j).unwrap();
    let p = m.get(ok.id).unwrap().clone();
    assert!(p.returning && p.cod.is_none() && p.state == State::InTransit);
    assert_eq!(p.recipient.uuid, "uuid-a");
    let ev = m.tick(p.arrive_at, &mut j);
    assert!(ev.iter().any(|e| e.kind == EventKind::ReturnedHome && e.notify.uuid == "uuid-a"));
    let items = m.claim(ok.id, "uuid-a", p.arrive_at, &mut j).unwrap();
    assert_eq!(items, vec![Stack::plain("minecraft:netherite_ingot", 3)]);
}

// ---- 13 timeout auto-return; late accept refused
#[test]
fn cod_timeout_auto_returns_and_late_accept_fails() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    let exp = m.get(ok.id).unwrap().expires_at.unwrap();
    assert_eq!(exp, ok.arrive_at + 72 * 3600);
    assert!(m.tick(exp - 1, &mut j).is_empty());
    let mut bw = MemWallet::with(&[(D, 99)]);
    assert_eq!(m.accept(ok.id, "uuid-b", exp, &mut bw, &mut j), Err(MailError::Expired));
    let ev = m.tick(exp, &mut j);
    assert!(ev.iter().any(|e| e.kind == EventKind::AutoReturned && e.notify.uuid == "uuid-a"));
    assert_eq!(bw.n(D), 99);
    let p = m.get(ok.id).unwrap().clone();
    assert!(p.returning && p.state == State::InTransit);
    m.tick(p.arrive_at, &mut j);
    assert_eq!(m.claim(ok.id, "uuid-a", p.arrive_at, &mut j).unwrap().len(), 1);
}

// ---- 14 double claim / double accept
#[test]
fn double_claim_and_double_accept_fail() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    let mut bw = MemWallet::with(&[(D, 40)]);
    m.accept(ok.id, "uuid-b", ok.arrive_at, &mut bw, &mut j).unwrap();
    assert!(matches!(m.accept(ok.id, "uuid-b", ok.arrive_at, &mut bw, &mut j), Err(MailError::WrongState(_))));
    assert_eq!(bw.n(D), 24, "paid exactly once");
    assert_eq!(m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap().len(), 1);
    assert!(matches!(m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j), Err(MailError::WrongState(_))));
    assert!(matches!(m.reject(ok.id, "uuid-b", ok.arrive_at, &mut j), Err(MailError::WrongState(_))));
}

// ---- 15 wrong player
#[test]
fn only_recipient_can_accept_or_claim() {
    let (mut m, _, _, _aw, mut j, ok) = cod_in_escrow();
    let mut w = MemWallet::with(&[(D, 99)]);
    assert_eq!(m.accept(ok.id, "uuid-evil", ok.arrive_at, &mut w, &mut j), Err(MailError::NotYours));
    assert_eq!(m.claim(ok.id, "uuid-evil", 0, &mut j), Err(MailError::NotYours));
    assert_eq!(w.n(D), 99);
}

// ---- 16 crash reload keeps in-transit + escrow, via real files
#[test]
fn crash_reload_restores_transit_and_escrow() {
    let dir = std::env::temp_dir().join(format!("leafmail-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mail.json");
    let (mut m, a, b) = world();
    let mut fj = FileJournal(path.clone());
    let mut aw = MemWallet::with(&[(D, 3), ("minecraft:gold_ingot", 9), (SPIDER_EYE, 2)]);
    let in_transit = m.send(req(a, b, Courier::Bat, &[(D, 3)], None, 0), &mut aw, &mut fj).unwrap();
    let escrow = m.send(req(a, b, Courier::Bat, &[("minecraft:gold_ingot", 9)], cod16(), 0), &mut aw, &mut fj).unwrap();
    m.tick(escrow.arrive_at - 50, &mut fj); // both departed, none arrived
    assert_eq!(m.get(in_transit.id).unwrap().state, State::InTransit);
    drop(m); // "crash"
    let (mut m, dropped) = Mail::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert!(dropped.is_empty());
    assert_eq!(m.get(in_transit.id).unwrap().state, State::InTransit);
    m.tick(escrow.arrive_at, &mut fj);
    assert_eq!(m.get(escrow.id).unwrap().state, State::DeliveredLocked);
    drop(m); // second crash while in escrow
    let (mut m, _) = Mail::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(m.get(escrow.id).unwrap().state, State::DeliveredLocked);
    let mut bw = MemWallet::with(&[(D, 16)]);
    m.accept(escrow.id, "uuid-b", escrow.arrive_at, &mut bw, &mut fj).unwrap();
    assert_eq!(bw.n(D), 0);
    std::fs::remove_dir_all(&dir).ok();
}

// ---- 17 Packing intent discarded on recovery (never duplicates)
#[test]
fn packing_state_discarded_on_recovery() {
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 5), (WHEAT_SEEDS, 1)]);
    let mut j = FailFrom::new(2); // intent persisted, commit fails
    assert!(m.send(req(a, b, Courier::Pigeon, &[(D, 5)], None, 0), &mut w, &mut j).is_err());
    assert_eq!(w.n(D), 5); // refunded in-process
    // The disk image is the Packing intent. A restart must drop it.
    let (m2, dropped) = Mail::from_bytes(&j.last).unwrap();
    assert_eq!(dropped.len(), 1);
    assert!(m2.parcels.is_empty());
    assert_eq!(m2.recovery_log.len(), 1);
    assert!(m2.recovery_log[0].contains("5xminecraft:diamond"));
}

// ---- 18 conservation across the whole COD lifecycle
#[test]
fn items_are_conserved_through_lifecycle() {
    let (mut m, a, b) = world();
    let mut aw = MemWallet::with(&[("minecraft:emerald", 64), (SPIDER_EYE, 1)]);
    let mut bw = MemWallet::with(&[(D, 16)]);
    let mut j = MemJournal::default();
    let total = |m: &Mail, aw: &MemWallet, bw: &MemWallet, item: &str| -> u32 {
        let escrow: u32 = m.parcels.values().filter(|p| !matches!(p.state, State::Claimed { .. }))
            .flat_map(|p| p.items.iter()).filter(|s| s.item == item).map(|s| s.count).sum();
        escrow + aw.n(item) + bw.n(item)
    };
    let ok = m.send(req(a, b, Courier::Bat, &[("minecraft:emerald", 64)], cod16(), 0), &mut aw, &mut j).unwrap();
    assert_eq!(total(&m, &aw, &bw, "minecraft:emerald"), 64);
    m.tick(ok.arrive_at, &mut j);
    let pay = m.accept(ok.id, "uuid-b", ok.arrive_at, &mut bw, &mut j).unwrap();
    assert_eq!(total(&m, &aw, &bw, D), 16);
    for s in m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap() { bw.give(&s); }
    assert_eq!(total(&m, &aw, &bw, "minecraft:emerald"), 64);
    let arr = m.get(pay).unwrap().arrive_at;
    m.tick(arr, &mut j);
    for s in m.claim(pay, "uuid-a", arr, &mut j).unwrap() { aw.give(&s); }
    assert_eq!((aw.n(D), bw.n(D), bw.n("minecraft:emerald")), (16, 0, 64));
}

// ---- 19 corrupt / inconsistent state rejected, not silently reset
#[test]
fn corrupt_state_is_rejected() {
    assert!(matches!(Mail::from_bytes(b"{not json"), Err(MailError::Corrupt(_))));
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 1), (WHEAT_SEEDS, 1)]);
    let mut j = MemJournal::default();
    m.send(req(a, b, Courier::Pigeon, &[(D, 1)], None, 0), &mut w, &mut j).unwrap();
    let mut bad = m.clone();
    bad.boxes.remove(&b);
    assert!(matches!(Mail::from_bytes(&bad.to_bytes()), Err(MailError::Corrupt(_))));
    let mut bad = m.clone();
    bad.schema = 99;
    assert!(matches!(Mail::from_bytes(&bad.to_bytes()), Err(MailError::Corrupt(_))));
}

// ---- 20 failed give reverts claim (player left mid-command)
#[test]
fn unclaim_restores_items_after_failed_give() {
    let (mut m, a, b) = world();
    let mut w = MemWallet::with(&[(D, 2), (WHEAT_SEEDS, 1)]);
    let mut j = MemJournal::default();
    let ok = m.send(req(a, b, Courier::Pigeon, &[(D, 2)], None, 0), &mut w, &mut j).unwrap();
    m.tick(ok.arrive_at, &mut j);
    let items = m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap();
    let mut gone = MemWallet { gone: true, ..Default::default() };
    assert!(!gone.give(&items[0]));
    m.unclaim(ok.id, items, &mut j).unwrap();
    assert_eq!(m.get(ok.id).unwrap().state, State::DeliveredOpen);
    assert_eq!(m.claim(ok.id, "uuid-b", ok.arrive_at, &mut j).unwrap().len(), 1);
}

// ---- 21 addressing: offline player, no self-send, note sanitising, deny list
#[test]
fn addressing_and_validation() {
    let (mut m, a, b) = world();
    assert_eq!(m.resolve_target("BOB").unwrap().id, b); // offline name via directory
    assert_eq!(m.resolve_target("bob-home").unwrap().id, b);
    assert!(matches!(m.resolve_target("nobody"), Err(MailError::NoSuchPlayer(_))));
    let mut w = MemWallet::with(&[(D, 5), (WHEAT_SEEDS, 5), ("minecraft:shulker_box", 1)]);
    let mut j = MemJournal::default();
    assert_eq!(m.send(req(a, a, Courier::Pigeon, &[(D, 1)], None, 0), &mut w, &mut j), Err(MailError::SelfSend));
    assert!(matches!(m.send(req(a, b, Courier::Pigeon, &[("minecraft:shulker_box", 1)], None, 0), &mut w, &mut j), Err(MailError::DeniedItem(_))));
    assert!(matches!(m.send(req(a, b, Courier::Pigeon, &[], None, 0), &mut w, &mut j), Err(MailError::EmptyParcel)));
    assert!(matches!(m.send(req(a, b, Courier::Pigeon, &[(D, 100)], None, 0), &mut w, &mut j), Err(MailError::BadItem(_))));
    let mut r = req(a, b, Courier::Pigeon, &[(D, 1)], Some(Cod { item: "bogus".into(), count: 1 }), 0);
    assert_eq!(m.send(r.clone(), &mut w, &mut j), Err(MailError::BadCod));
    r.cod = None;
    r.note = Some("  hello\u{7}\nworld ".into());
    let ok = m.send(r, &mut w, &mut j).unwrap();
    assert_eq!(m.get(ok.id).unwrap().note.as_deref(), Some("helloworld"));
    assert_eq!(normalize_item("Diamond"), D);
}

// ---- 22 config from TOML (partial file keeps defaults)
#[test]
fn config_toml_partial_override() {
    let c = Config::from_toml("cod_timeout_secs = 86400\nbat_blocks_per_sec = 60.0\n").unwrap();
    assert_eq!((c.cod_timeout_secs, c.bat_blocks_per_sec, c.pigeon_blocks_per_sec), (86400, 60.0, 25.0));
    assert!(Config::from_toml("cod_timeout_secs = \"soon\"").is_err());
}

// ---- 23 shift-click registration name parsing
#[test]
fn custom_name_parsing() {
    let s = r#"{id:"minecraft:paper",count:1,components:{"minecraft:custom_name":'"Bob Home"'}}"#;
    assert_eq!(custom_name_from_snbt(s).as_deref(), Some("bob-home"));
    assert_eq!(custom_name_from_snbt(r#"{id:"minecraft:paper",count:1}"#), None);
    assert_eq!(custom_name_from_snbt(r#"{components:{"minecraft:custom_name":'"x"'}}"#), None); // too short
}
